//! SQLite clipboard and capture history.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use image::RgbaImage;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::annotation::Annotation;

#[derive(Default, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub annotations: Vec<Annotation>,
}

#[derive(Default)]
pub struct NewEntry {
    /// "text", "html", "image", "files" or "ocr".
    pub kind: &'static str,
    pub text: String,
    pub html: Option<String>,
    pub image: Option<Vec<u8>>,
    pub thumb: Option<Vec<u8>>,
    /// Un-annotated image, kept so annotations stay editable.
    pub source: Option<Vec<u8>>,
    pub meta: Meta,
    pub hash: String,
}

pub struct Entry {
    pub id: i64,
    pub kind: String,
    pub text: String,
    pub thumb: Option<Vec<u8>>,
    pub pinned: bool,
    pub used_at: i64,
}

pub struct Full {
    pub kind: String,
    pub text: String,
    pub html: Option<String>,
    pub image: Option<Vec<u8>>,
    pub source: Option<Vec<u8>>,
    pub meta: Meta,
}

pub fn hash(parts: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

impl NewEntry {
    pub fn text(kind: &'static str, text: String, html: Option<String>) -> Self {
        let hash = hash(&[kind.as_bytes(), text.as_bytes(), html.as_deref().unwrap_or("").as_bytes()]);
        Self { kind, text, html, hash, ..Default::default() }
    }

    pub fn files(files: Vec<String>) -> Self {
        let text = files.join("\n");
        let mut entry = Self::text("files", text, None);
        entry.meta.files = files;
        entry
    }

    pub fn image(img: &RgbaImage) -> Result<Self> {
        let (w, h) = img.dimensions();
        let thumb = image::imageops::thumbnail(img, (w * 64 / h.max(1)).clamp(1, 160), h.clamp(1, 64));
        Ok(Self {
            kind: "image",
            text: format!("Image {w}\u{d7}{h}"),
            image: Some(png(img)?),
            thumb: Some(png(&thumb)?),
            hash: hash(&[&w.to_le_bytes(), &h.to_le_bytes(), img.as_raw()]),
            meta: Meta { width: w, height: h, ..Default::default() },
            ..Default::default()
        })
    }
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        // secure_delete overwrites removed records instead of leaving them in free pages.
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA secure_delete=ON;
             CREATE TABLE IF NOT EXISTS entries (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               kind TEXT NOT NULL,
               text TEXT NOT NULL,
               html TEXT,
               image BLOB,
               thumb BLOB,
               source BLOB,
               meta TEXT NOT NULL,
               hash TEXT NOT NULL UNIQUE,
               pinned INTEGER NOT NULL DEFAULT 0,
               used_at INTEGER NOT NULL
             );",
        )?;
        Ok(Self { conn })
    }

    /// Inserts, or moves an identical entry to the top, then prunes old unpinned rows.
    pub fn add(&self, e: NewEntry, max: usize) -> Result<()> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
        self.conn.execute(
            "INSERT INTO entries (kind, text, html, image, thumb, source, meta, hash, used_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(hash) DO UPDATE SET used_at = excluded.used_at,
               meta = excluded.meta, source = excluded.source",
            params![e.kind, e.text, e.html, e.image, e.thumb, e.source, serde_json::to_string(&e.meta)?, e.hash, now],
        )?;
        self.conn.execute(
            "DELETE FROM entries WHERE pinned = 0 AND id NOT IN
               (SELECT id FROM entries WHERE pinned = 0 ORDER BY used_at DESC, id DESC LIMIT ?1)",
            [max as i64],
        )?;
        Ok(())
    }

    pub fn list(&self, query: &str, limit: usize) -> Result<Vec<Entry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, substr(text, 1, 300), thumb, pinned, used_at FROM entries
             WHERE ?1 = '' OR instr(lower(text), lower(?1)) > 0
             ORDER BY pinned DESC, used_at DESC, id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![query, limit as i64], |r| {
            Ok(Entry {
                id: r.get(0)?,
                kind: r.get(1)?,
                text: r.get(2)?,
                thumb: r.get(3)?,
                pinned: r.get(4)?,
                used_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get(&self, id: i64) -> Result<Option<Full>> {
        let row = self
            .conn
            .query_row(
                "SELECT kind, text, html, image, source, meta FROM entries WHERE id = ?1",
                [id],
                |r| {
                    Ok(Full {
                        kind: r.get(0)?,
                        text: r.get(1)?,
                        html: r.get(2)?,
                        image: r.get(3)?,
                        source: r.get(4)?,
                        meta: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default(),
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn set_pinned(&self, id: i64, pinned: bool) -> Result<()> {
        self.conn.execute("UPDATE entries SET pinned = ?2 WHERE id = ?1", params![id, pinned])?;
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM entries WHERE id = ?1", [id])?;
        self.scrub()
    }

    pub fn clear(&self, keep_pinned: bool) -> Result<()> {
        self.conn.execute("DELETE FROM entries WHERE pinned = 0 OR ?1 = 0", [keep_pinned])?;
        self.conn.execute_batch("VACUUM;")?;
        self.scrub()
    }

    /// Removes deleted content that still sits in the write-ahead log.
    fn scrub(&self) -> Result<()> {
        self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_pin_prune_and_clear() {
        let store = Store::init(Connection::open_in_memory().unwrap()).unwrap();
        let add = |s: &str| store.add(NewEntry::text("text", s.into(), None), 2).unwrap();
        add("a");
        add("a");
        assert_eq!(store.list("", 10).unwrap().len(), 1);
        let a = store.list("a", 10).unwrap()[0].id;
        store.set_pinned(a, true).unwrap();
        add("b");
        add("c");
        add("d");
        let texts: Vec<_> = store.list("", 10).unwrap().into_iter().map(|e| e.text).collect();
        assert_eq!(texts, ["a", "d", "c"]);
        store.clear(true).unwrap();
        assert_eq!(store.list("", 10).unwrap().len(), 1);
        store.clear(false).unwrap();
        assert!(store.list("", 10).unwrap().is_empty());
    }
}
