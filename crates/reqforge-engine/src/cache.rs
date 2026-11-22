use reqforge_core::{CodeAnnotation, Diagnostic, Requirement};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use thiserror::Error;

const CACHE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("SQLite cache error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("cache IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cache serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CachedPayload {
    Spec {
        requirements: Vec<Requirement>,
        diagnostics: Vec<Diagnostic>,
    },
    Source {
        annotations: Vec<CodeAnnotation>,
    },
}

#[derive(Debug, Clone)]
pub struct CachedEntry {
    pub rel_path: String,
    pub mtime_ns: i64,
    pub size: u64,
    pub blake3: String,
    pub payload: CachedPayload,
}

pub struct IncrementalCache {
    conn: Connection,
}

impl IncrementalCache {
    /// Open or initialize the SQLite content-addressed cache database.
    // @req[impl RF-CACHE-001@v1]
    pub fn open(path: &Path) -> Result<Self, CacheError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS file_cache (
                 rel_path TEXT PRIMARY KEY,
                 mtime_ns INTEGER NOT NULL,
                 size INTEGER NOT NULL,
                 blake3 TEXT NOT NULL,
                 payload_json TEXT NOT NULL
             );",
        )?;

        let existing_ver: Option<String> = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'schema_version'",
                [],
                |row| row.get(0),
            )
            .ok();
        let target_ver = CACHE_SCHEMA_VERSION.to_string();
        if existing_ver.as_deref() != Some(target_ver.as_str()) {
            conn.execute("DELETE FROM file_cache", [])?;
            conn.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('schema_version', ?1)",
                params![target_ver],
            )?;
        }

        Ok(Self { conn })
    }

    // @req[impl RF-CACHE-001@v1]
    pub fn load_all(&self) -> Result<HashMap<String, CachedEntry>, CacheError> {
        let mut stmt = self
            .conn
            .prepare("SELECT rel_path, mtime_ns, size, blake3, payload_json FROM file_cache")?;
        let mut rows = stmt.query([])?;
        let mut map = HashMap::new();
        while let Some(row) = rows.next()? {
            let rel_path: String = row.get(0)?;
            let mtime_ns: i64 = row.get(1)?;
            let size: i64 = row.get(2)?;
            let blake3: String = row.get(3)?;
            let payload_json: String = row.get(4)?;
            if let Ok(payload) = serde_json::from_str::<CachedPayload>(&payload_json) {
                map.insert(
                    rel_path.clone(),
                    CachedEntry {
                        rel_path,
                        mtime_ns,
                        size: size.max(0) as u64,
                        blake3,
                        payload,
                    },
                );
            }
        }
        Ok(map)
    }

    // @req[impl RF-CACHE-001@v1]
    pub fn upsert_batch(&mut self, entries: &[CachedEntry]) -> Result<(), CacheError> {
        if entries.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO file_cache (rel_path, mtime_ns, size, blake3, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for e in entries {
                let json = serde_json::to_string(&e.payload)?;
                stmt.execute(params![
                    e.rel_path,
                    e.mtime_ns,
                    e.size as i64,
                    e.blake3,
                    json
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
