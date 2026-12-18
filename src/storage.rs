use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::Path;
use uuid::Uuid;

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

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path)?;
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
        let hash = format!("{:x}", fnv1a(text.as_bytes()));
        let changed = self.connection.execute(
            "INSERT OR IGNORE INTO clipboard_history
             (id, kind, text_content, mime_type, created_at, content_hash)
             VALUES (?1, 'text', ?2, 'text/plain', ?3, ?4)",
            params![
                Uuid::new_v4().to_string(),
                text,
                Utc::now().to_rfc3339(),
                hash
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn search_text(&self, query: &str, limit: usize) -> Result<Vec<HistoryItem>> {
        let mut statement = self.connection.prepare(
            "SELECT id, kind, text_content, mime_type, binary_content, created_at, pinned
             FROM clipboard_history WHERE text_content LIKE ?1
             ORDER BY pinned DESC, created_at DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![format!("%{}%", query), limit as i64], |row| {
            let timestamp: String = row.get(5)?;
            Ok(HistoryItem {
                id: row.get(0)?,
                kind: row.get(1)?,
                text_content: row.get(2)?,
                mime_type: row.get(3)?,
                binary_content: row.get(4)?,
                created_at: DateTime::parse_from_rfc3339(&timestamp)
                    .map(|v| v.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                pinned: row.get::<_, i64>(6)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<()> {
        self.connection.execute(
            "UPDATE clipboard_history SET pinned=?1 WHERE id=?2",
            params![pinned as i64, id],
        )?;
        Ok(())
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

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}
