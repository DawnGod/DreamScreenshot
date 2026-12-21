use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;
use crate::models::{ClipboardEntry, ClipboardKind};

pub struct HistoryStore { connection: Connection }
impl HistoryStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        if let Some(parent)=path.as_ref().parent(){std::fs::create_dir_all(parent)?;}
        let connection=Connection::open(path)?;
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
          CREATE TABLE IF NOT EXISTS clipboard_history(
          id TEXT PRIMARY KEY,kind TEXT NOT NULL,text_content TEXT,image_path TEXT,
          created_at TEXT NOT NULL,pinned INTEGER NOT NULL DEFAULT 0);
          CREATE INDEX IF NOT EXISTS idx_clipboard_created ON clipboard_history(created_at DESC);")?;
        Ok(Self{connection})
    }
    pub fn insert(&self,e:&ClipboardEntry)->Result<()> {
        self.connection.execute("INSERT OR REPLACE INTO clipboard_history(id,kind,text_content,image_path,created_at,pinned) VALUES(?1,?2,?3,?4,?5,?6)",
          params![e.id,e.kind.as_str(),e.text,e.image_path,e.created_at.to_rfc3339(),e.pinned as i32])?;
        self.prune_unpinned(500)?;
        Ok(())
    }
    pub fn recent(&self,limit:usize)->Result<Vec<ClipboardEntry>> {
        let mut s=self.connection.prepare("SELECT id,kind,text_content,image_path,created_at,pinned FROM clipboard_history ORDER BY pinned DESC,created_at DESC LIMIT ?1")?;
        let rows=s.query_map([limit.min(1000) as i64],|r|{
            let k:String=r.get(1)?; let d:String=r.get(4)?;
            Ok(ClipboardEntry{id:r.get(0)?,kind:match k.as_str(){"text"=>ClipboardKind::Text,"image"=>ClipboardKind::Image,"html"=>ClipboardKind::Html,"files"=>ClipboardKind::Files,_=>ClipboardKind::Unknown},text:r.get(2)?,image_path:r.get(3)?,created_at:chrono::DateTime::parse_from_rfc3339(&d).map(|v|v.with_timezone(&chrono::Utc)).unwrap_or_else(|_|chrono::Utc::now()),pinned:r.get::<_,i32>(5)?!=0})
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub fn search_text(&self,q:&str,limit:usize)->Result<Vec<ClipboardEntry>> {
        let pattern=format!("%{}%",q.replace('%',"\\%").replace('_',"\\_"));
        let mut s=self.connection.prepare("SELECT id,kind,text_content,image_path,created_at,pinned FROM clipboard_history WHERE text_content LIKE ?1 ESCAPE '\\' ORDER BY pinned DESC,created_at DESC LIMIT ?2")?;
        let rows=s.query_map(params![pattern,limit.min(1000) as i64],|r|{
            let k:String=r.get(1)?; let d:String=r.get(4)?;
            let kind=match k.as_str() {
                "text"=>ClipboardKind::Text,
                "image"=>ClipboardKind::Image,
                "html"=>ClipboardKind::Html,
                "files"=>ClipboardKind::Files,
                _=>ClipboardKind::Unknown,
            };
            Ok(ClipboardEntry{id:r.get(0)?,kind,text:r.get(2)?,image_path:r.get(3)?,created_at:chrono::DateTime::parse_from_rfc3339(&d).map(|v|v.with_timezone(&chrono::Utc)).unwrap_or_else(|_|chrono::Utc::now()),pinned:r.get::<_,i32>(5)?!=0})
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub fn set_pinned(&self,id:&str,pinned:bool)->Result<()> {self.connection.execute("UPDATE clipboard_history SET pinned=?1 WHERE id=?2",params![pinned as i32,id])?;Ok(())}
    pub fn delete(&self,id:&str)->Result<()> {self.connection.execute("DELETE FROM clipboard_history WHERE id=?1",[id])?;Ok(())}
    pub fn clear_unpinned(&self)->Result<()> {self.connection.execute("DELETE FROM clipboard_history WHERE pinned=0",[])?;Ok(())}
    /// Keep the newest unpinned entries; pinned entries are never removed by retention.
    pub fn prune_unpinned(&self,max_entries:usize)->Result<usize> {
        let removed=self.connection.execute("DELETE FROM clipboard_history WHERE pinned=0 AND id NOT IN (SELECT id FROM clipboard_history WHERE pinned=0 ORDER BY created_at DESC LIMIT ?1)",[max_entries.min(100_000) as i64])?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ClipboardEntry;

    #[test]
    fn retention_keeps_pinned_and_limits_unpinned_rows() {
        let path=std::env::temp_dir().join(format!("dream-screenshot-{}.sqlite3",uuid::Uuid::new_v4()));
        let store=HistoryStore::open(&path).unwrap();
        let mut pinned=ClipboardEntry::text("keep pinned".into());
        pinned.pinned=true;
        store.insert(&pinned).unwrap();
        for i in 0..5 {
            let entry=ClipboardEntry::text(format!("item {i}"));
            store.insert(&entry).unwrap();
        }
        store.prune_unpinned(2).unwrap();
        let entries=store.recent(20).unwrap();
        assert!(entries.iter().any(|entry| entry.id==pinned.id && entry.pinned));
        assert_eq!(entries.iter().filter(|entry| !entry.pinned).count(),2);
        drop(store);
        let _=std::fs::remove_file(&path);
    }

    #[test]
    fn search_preserves_clipboard_kinds() {
        let path=std::env::temp_dir().join(format!("dream-screenshot-{}.sqlite3",uuid::Uuid::new_v4()));
        let store=HistoryStore::open(&path).unwrap();
        let entry=ClipboardEntry::text("searchable phrase".into());
        store.insert(&entry).unwrap();
        let results=store.search_text("searchable",10).unwrap();
        assert_eq!(results.len(),1);
        assert!(matches!(results[0].kind,ClipboardKind::Text));
        drop(store);
        let _=std::fs::remove_file(&path);
    }
}
