//! SQLite history: deduplicated, searchable, with pinning and deletion.

use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::annotation::Annotation;

const MAX_UNPINNED: i64 = 500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    Image,
    Files,
    Screenshot,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Image => "image",
            Kind::Files => "files",
            Kind::Screenshot => "screenshot",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "image" => Kind::Image,
            "files" => Kind::Files,
            "screenshot" => Kind::Screenshot,
            _ => Kind::Text,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Text,
    Images,
    Files,
    Pinned,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct Meta {
    pub width: u32,
    pub height: u32,
    pub files: Vec<PathBuf>,
    pub annotations: Vec<Annotation>,
    pub ocr_text: Option<String>,
}

pub struct NewItem {
    pub kind: Kind,
    pub text: String,
    pub html: Option<String>,
    pub blob: Option<Vec<u8>>,
    pub thumb: Option<Vec<u8>>,
    pub meta: Meta,
}

impl NewItem {
    pub fn new(kind: Kind) -> Self {
        Self { kind, text: String::new(), html: None, blob: None, thumb: None, meta: Meta::default() }
    }

    fn hash(&self) -> Result<String> {
        let mut hasher = Sha256::new();
        hasher.update(self.kind.as_str());
        hasher.update(&self.text);
        hasher.update(self.blob.as_deref().unwrap_or_default());
        hasher.update(serde_json::to_vec(&(&self.meta.files, &self.meta.annotations))?);
        Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: i64,
    pub kind: Kind,
    pub text: String,
    pub thumb: Option<Vec<u8>>,
    pub meta: Meta,
    pub pinned: bool,
    pub created_at: i64,
}

/// Full payload, loaded only when an item is used.
pub struct Content {
    pub html: Option<String>,
    pub blob: Option<Vec<u8>>,
}

/// A deleted entry, held in memory so that the deletion can be undone.
pub struct Removed {
    pub id: i64,
    row: Vec<Value>,
}

const COLUMNS: &str = "id, kind, text, thumb, meta, pinned, created_at";
/// Every column, to put a deleted row back exactly as it was.
const ROW: &str = "id, kind, text, html, blob, thumb, meta, search, hash, pinned, created_at";

fn item(row: &Row) -> rusqlite::Result<Item> {
    Ok(Item {
        id: row.get(0)?,
        kind: Kind::parse(&row.get::<_, String>(1)?),
        text: row.get(2)?,
        thumb: row.get(3)?,
        meta: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default(),
        pinned: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn search_text(text: &str, meta: &Meta) -> String {
    let files: Vec<String> = meta.files.iter().map(|f| f.display().to_string()).collect();
    format!("{text}\n{}\n{}", files.join("\n"), meta.ocr_text.as_deref().unwrap_or("")).to_lowercase()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let db = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        Self::init(db)
    }

    fn init(db: Connection) -> Result<Self> {
        db.execute_batch(
            "PRAGMA secure_delete = ON;
             CREATE TABLE IF NOT EXISTS items (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 kind TEXT NOT NULL,
                 text TEXT NOT NULL,
                 html TEXT,
                 blob BLOB,
                 thumb BLOB,
                 meta TEXT NOT NULL,
                 search TEXT NOT NULL,
                 hash TEXT NOT NULL UNIQUE,
                 pinned INTEGER NOT NULL DEFAULT 0,
                 created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        Ok(Self { db })
    }

    /// Insert, or move an identical existing item to the top.
    pub fn add(&self, new: NewItem) -> Result<i64> {
        let id = self.db.query_row(
            "INSERT INTO items (kind, text, html, blob, thumb, meta, search, hash, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(hash) DO UPDATE SET created_at = excluded.created_at, html = excluded.html
             RETURNING id",
            params![
                new.kind.as_str(),
                new.text,
                new.html,
                new.blob,
                new.thumb,
                serde_json::to_string(&new.meta)?,
                search_text(&new.text, &new.meta),
                new.hash()?,
                now(),
            ],
            |row| row.get(0),
        )?;
        self.db.execute(
            "DELETE FROM items WHERE pinned = 0 AND id NOT IN (
                 SELECT id FROM items WHERE pinned = 0 ORDER BY created_at DESC, id DESC LIMIT ?1)",
            [MAX_UNPINNED],
        )?;
        Ok(id)
    }

    pub fn list(&self, query: &str, filter: Filter) -> Result<Vec<Item>> {
        let condition = match filter {
            Filter::All => "1",
            Filter::Text => "kind = 'text'",
            Filter::Images => "kind IN ('image', 'screenshot')",
            Filter::Files => "kind = 'files'",
            Filter::Pinned => "pinned = 1",
        };
        let mut statement = self.db.prepare(&format!(
            "SELECT {COLUMNS} FROM items WHERE {condition} AND (?1 = '' OR instr(search, ?1) > 0)
             ORDER BY pinned DESC, created_at DESC, id DESC LIMIT 100"
        ))?;
        let rows = statement.query_map([query.to_lowercase()], item)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get(&self, id: i64) -> Result<Option<(Item, Content)>> {
        Ok(self
            .db
            .query_row(
                &format!("SELECT {COLUMNS}, html, blob FROM items WHERE id = ?1"),
                [id],
                |row| Ok((item(row)?, Content { html: row.get(7)?, blob: row.get(8)? })),
            )
            .optional()?)
    }

    pub fn set_pinned(&self, id: i64, pinned: bool) -> Result<()> {
        self.db.execute("UPDATE items SET pinned = ?2 WHERE id = ?1", params![id, pinned])?;
        Ok(())
    }

    pub fn touch(&self, id: i64) -> Result<()> {
        self.db.execute("UPDATE items SET created_at = ?2 WHERE id = ?1", params![id, now()])?;
        Ok(())
    }

    pub fn set_ocr(&self, id: i64, text: &str) -> Result<()> {
        if let Some((mut found, _)) = self.get(id)? {
            found.meta.ocr_text = Some(text.to_string());
            self.db.execute(
                "UPDATE items SET meta = ?2, search = ?3 WHERE id = ?1",
                params![id, serde_json::to_string(&found.meta)?, search_text(&found.text, &found.meta)],
            )?;
        }
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM items WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Delete an entry and hand it back, for `restore`.
    pub fn remove(&self, id: i64) -> Result<Option<Removed>> {
        let found = self
            .db
            .query_row(&format!("SELECT {ROW} FROM items WHERE id = ?1"), [id], |row| {
                (0..11usize).map(|i| row.get::<_, Value>(i)).collect::<rusqlite::Result<Vec<_>>>()
            })
            .optional()?;
        self.delete(id)?;
        Ok(found.map(|row| Removed { id, row }))
    }

    /// Put a removed entry back, unless the same content has returned since.
    pub fn restore(&self, removed: &Removed) -> Result<()> {
        self.db.execute(
            &format!("INSERT OR IGNORE INTO items ({ROW}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"),
            params_from_iter(removed.row.clone()),
        )?;
        Ok(())
    }

    /// Remove records and compact the file so content does not linger.
    pub fn clear(&self, keep_pinned: bool) -> Result<()> {
        self.db.execute("DELETE FROM items WHERE ?1 = 0 OR pinned = 0", [keep_pinned])?;
        self.db.execute_batch("VACUUM")?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.db
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn exclusions(&self) -> Vec<String> {
        self.setting("exclusions")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn set_exclusions(&self, list: &[String]) -> Result<()> {
        self.set_setting("exclusions", &serde_json::to_string(list)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> NewItem {
        NewItem { text: value.into(), ..NewItem::new(Kind::Text) }
    }

    #[test]
    fn dedupe_search_pin_and_clear() {
        let store = Store::init(Connection::open_in_memory().unwrap()).unwrap();
        let first = store.add(text("Alpha")).unwrap();
        assert_eq!(store.add(text("Alpha")).unwrap(), first);
        let second = store.add(text("截图 beta")).unwrap();
        assert_eq!(store.list("", Filter::All).unwrap().len(), 2);
        assert_eq!(store.list("ALPHA", Filter::All).unwrap()[0].id, first);
        assert_eq!(store.list("截图", Filter::Text).unwrap()[0].id, second);
        store.set_ocr(second, "Gamma").unwrap();
        assert_eq!(store.list("gamma", Filter::All).unwrap().len(), 1);
        store.set_pinned(first, true).unwrap();
        store.clear(true).unwrap();
        assert_eq!(store.list("", Filter::All).unwrap().len(), 1);
        store.clear(false).unwrap();
        assert!(store.list("", Filter::All).unwrap().is_empty());
    }

    #[test]
    fn a_deletion_can_be_undone() {
        let store = Store::init(Connection::open_in_memory().unwrap()).unwrap();
        let id = store.add(text("once")).unwrap();
        store.set_pinned(id, true).unwrap();
        let removed = store.remove(id).unwrap().unwrap();
        assert!(store.list("", Filter::All).unwrap().is_empty());
        store.restore(&removed).unwrap();
        let kept = store.list("once", Filter::Pinned).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].id, id);
    }

    #[test]
    fn prunes_old_unpinned_items() {
        let store = Store::init(Connection::open_in_memory().unwrap()).unwrap();
        let keep = store.add(text("keep")).unwrap();
        store.set_pinned(keep, true).unwrap();
        for i in 0..MAX_UNPINNED + 5 {
            store.add(text(&i.to_string())).unwrap();
        }
        let count: i64 = store.db.query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0)).unwrap();
        assert_eq!(count, MAX_UNPINNED + 1);
    }
}
