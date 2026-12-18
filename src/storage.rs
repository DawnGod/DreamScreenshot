use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

const MAX_HISTORY_IMAGE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryItem {
    pub id: String,
    pub kind: String,
    pub text_content: Option<String>,
    pub mime_type: Option<String>,
    pub binary_content: Option<Vec<u8>>,
    pub created_at: DateTime<Utc>,
    pub pinned: bool,
}

pub struct Store {
    connection: Connection,
}

/// Returns the per-user application data path used for local clipboard history.
pub fn default_database_path() -> Result<PathBuf> {
    #[cfg(windows)]
    let root = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .context("APPDATA and LOCALAPPDATA are not set")?;

    #[cfg(not(windows))]
    let root = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".local").join("share"))
        })
        .context("XDG_DATA_HOME and HOME are not set")?;

    Ok(root.join("DreamScreenshot").join("clipboard-history.sqlite3"))
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path)?;
        connection.busy_timeout(std::time::Duration::from_secs(3))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS clipboard_history (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                text_content TEXT,
                mime_type TEXT,
                binary_content BLOB,
                created_at TEXT NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                content_hash TEXT NOT NULL UNIQUE
            );
            CREATE INDEX IF NOT EXISTS idx_clipboard_created ON clipboard_history(created_at DESC);
            CREATE INDEX IF NOT EXISTS idx_clipboard_kind ON clipboard_history(kind);
            CREATE INDEX IF NOT EXISTS idx_clipboard_pinned ON clipboard_history(pinned);",
        )?;
        Ok(Self { connection })
    }

    pub fn insert_text(&self, text: &str) -> Result<bool> {
        if text.trim().is_empty() {
            return Ok(false);
        }
        anyhow::ensure!(text.len() <= 4 * 1024 * 1024, "clipboard text exceeds 4 MiB");
        let hash = format!("{:x}", fnv1a([b"text\0".as_slice(), text.as_bytes()].concat().as_slice()));
        let changed = self.connection.execute(
            "INSERT OR IGNORE INTO clipboard_history
             (id, kind, text_content, mime_type, created_at, content_hash)
             VALUES (?1, 'text', ?2, 'text/plain', ?3, ?4)",
            params![Uuid::new_v4().to_string(), text, Utc::now().to_rfc3339(), hash],
        )?;
        Ok(changed > 0)
    }

    pub fn insert_image(&self, png: &[u8]) -> Result<bool> {
        anyhow::ensure!(!png.is_empty(), "clipboard image data is empty");
        anyhow::ensure!(
            png.len() <= MAX_HISTORY_IMAGE_BYTES,
            "clipboard image exceeds the 64 MiB history limit"
        );
        let hash = format!("{:x}", fnv1a([b"image/png\0".as_slice(), png].concat().as_slice()));
        let changed = self.connection.execute(
            "INSERT OR IGNORE INTO clipboard_history
             (id, kind, mime_type, binary_content, created_at, content_hash)
             VALUES (?1, 'image', 'image/png', ?2, ?3, ?4)",
            params![Uuid::new_v4().to_string(), png, Utc::now().to_rfc3339(), hash],
        )?;
        Ok(changed > 0)
    }

    /// Returns lightweight rows for the history view. Image blobs are loaded on demand.
    pub fn list_recent(&self, limit: usize) -> Result<Vec<HistoryItem>> {
        let limit = limit.clamp(1, 500);
        let mut statement = self.connection.prepare(
            "SELECT id, kind, text_content, mime_type, NULL, created_at, pinned
             FROM clipboard_history
             ORDER BY pinned DESC, created_at DESC LIMIT ?1",
        )?;
        let rows = statement.query_map([limit as i64], row_to_history_item)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get(&self, id: &str) -> Result<Option<HistoryItem>> {
        self.connection
            .query_row(
                "SELECT id, kind, text_content, mime_type, binary_content, created_at, pinned
                 FROM clipboard_history WHERE id=?1",
                [id],
                row_to_history_item,
            )
            .optional()
            .context("reading clipboard history item")
    }

    pub fn search_text(&self, query: &str, limit: usize) -> Result<Vec<HistoryItem>> {
        let mut statement = self.connection.prepare(
            "SELECT id, kind, text_content, mime_type, NULL, created_at, pinned
             FROM clipboard_history WHERE text_content LIKE ?1
             ORDER BY pinned DESC, created_at DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![format!("%{}%", query), limit.clamp(1, 500) as i64], row_to_history_item)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<()> {
        self.connection.execute(
            "UPDATE clipboard_history SET pinned=?1 WHERE id=?2",
            params![pinned as i64, id],
        )?;
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<bool> {
        Ok(self.connection.execute("DELETE FROM clipboard_history WHERE id=?1", [id])? > 0)
    }

    pub fn clear_unpinned(&self) -> Result<usize> {
        Ok(self.connection.execute("DELETE FROM clipboard_history WHERE pinned=0", [])?)
    }

    pub fn prune_unpinned(&self, keep: usize) -> Result<usize> {
        Ok(self.connection.execute(
            "DELETE FROM clipboard_history WHERE pinned=0 AND id NOT IN (
                SELECT id FROM clipboard_history WHERE pinned=0
                ORDER BY created_at DESC LIMIT ?1
            )",
            params![keep as i64],
        )?)
    }
}

fn row_to_history_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryItem> {
    let timestamp: String = row.get(5)?;
    Ok(HistoryItem {
        id: row.get(0)?,
        kind: row.get(1)?,
        text_content: row.get(2)?,
        mime_type: row.get(3)?,
        binary_content: row.get(4)?,
        created_at: DateTime::parse_from_rfc3339(&timestamp)
            .map(|value| value.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
        pinned: row.get::<_, i64>(6)? != 0,
    })
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn identical_text_is_deduplicated() {
        let directory = tempdir().unwrap();
        let store = Store::open(&directory.path().join("history.sqlite3")).unwrap();

        assert!(store.insert_text("hello").unwrap());
        assert!(!store.insert_text("hello").unwrap());
        assert_eq!(store.list_recent(10).unwrap().len(), 1);
    }

    #[test]
    fn image_payload_is_deduplicated_and_loaded_on_demand() {
        let directory = tempdir().unwrap();
        let store = Store::open(&directory.path().join("history.sqlite3")).unwrap();
        let png = b"unit-test-png-data";

        assert!(store.insert_image(png).unwrap());
        assert!(!store.insert_image(png).unwrap());

        let summaries = store.list_recent(10).unwrap();
        assert_eq!(summaries.len(), 1);
        assert!(summaries[0].binary_content.is_none());

        let loaded = store.get(&summaries[0].id).unwrap().unwrap();
        assert_eq!(loaded.binary_content.unwrap(), png);
    }

    #[test]
    fn pinned_items_survive_unpinned_retention_cleanup() {
        let directory = tempdir().unwrap();
        let store = Store::open(&directory.path().join("history.sqlite3")).unwrap();

        store.insert_text("first").unwrap();
        store.insert_text("second").unwrap();
        let items = store.list_recent(10).unwrap();
        store.set_pinned(&items[0].id, true).unwrap();

        store.prune_unpinned(0).unwrap();
        let remaining = store.list_recent(10).unwrap();
        assert_eq!(remaining.len(), 1);
        assert!(remaining[0].pinned);
    }
}
