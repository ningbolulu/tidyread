use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub struct Ledger {
    connection: Connection,
}

#[derive(Debug, Clone)]
pub struct FileRecord {
    pub path: String,
    pub kind: String,
    pub size: u64,
    pub mtime_ns: i128,
    pub sha256: String,
    pub state: String,
    pub reason: Option<String>,
}

impl Ledger {
    pub fn open(workspace: &Path) -> rusqlite::Result<Self> {
        let connection = Connection::open(workspace.join("state.db"))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS runs (
                id TEXT PRIMARY KEY,
                started_at TEXT NOT NULL,
                status TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS files (
                id INTEGER PRIMARY KEY,
                path TEXT NOT NULL UNIQUE,
                kind TEXT NOT NULL,
                size INTEGER NOT NULL,
                mtime_ns TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                state TEXT NOT NULL,
                reason TEXT,
                scanned_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_files_state ON files(state);
            CREATE TABLE IF NOT EXISTS evidence (
                id INTEGER PRIMARY KEY,
                run_id TEXT NOT NULL,
                stage TEXT NOT NULL,
                path TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS moves (
                id INTEGER PRIMARY KEY,
                run_id TEXT NOT NULL,
                file_id INTEGER NOT NULL,
                source TEXT NOT NULL,
                target TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                status TEXT NOT NULL,
                moved_at TEXT NOT NULL
            );
            ",
        )?;
        Ok(Self { connection })
    }

    pub fn record_file(&self, record: &FileRecord, scanned_at: &str) -> rusqlite::Result<()> {
        self.connection.execute(
            "INSERT INTO files(path, kind, size, mtime_ns, sha256, state, reason, scanned_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(path) DO UPDATE SET kind=excluded.kind, size=excluded.size,
             mtime_ns=excluded.mtime_ns, sha256=excluded.sha256, state=excluded.state,
             reason=excluded.reason, scanned_at=excluded.scanned_at",
            params![record.path, record.kind, record.size as i64, record.mtime_ns.to_string(), record.sha256, record.state, record.reason, scanned_at],
        )?;
        Ok(())
    }

    pub fn file_count(&self) -> rusqlite::Result<u64> {
        self.connection.query_row("SELECT COUNT(*) FROM files", [], |row| row.get(0))
    }

    #[allow(dead_code)]
    pub fn state_for_path(&self, path: &str) -> rusqlite::Result<Option<String>> {
        self.connection.query_row("SELECT state FROM files WHERE path = ?1", [path], |row| row.get(0)).optional()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn records_and_updates_a_file() {
        let suffix = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let root = std::env::temp_dir().join(format!("tidyread-ledger-{suffix}"));
        std::fs::create_dir_all(&root).expect("workspace");
        let ledger = Ledger::open(&root).expect("ledger");
        let record = FileRecord { path: "/tmp/example.txt".into(), kind: "file".into(), size: 12, mtime_ns: 1, sha256: "abc".into(), state: "included".into(), reason: None };
        ledger.record_file(&record, "now").expect("insert");
        assert_eq!(ledger.file_count().expect("count"), 1);
        assert_eq!(ledger.state_for_path("/tmp/example.txt").expect("state").as_deref(), Some("included"));
        let updated = FileRecord { state: "protected".into(), reason: Some("git repository".into()), ..record };
        ledger.record_file(&updated, "later").expect("update");
        assert_eq!(ledger.file_count().expect("count"), 1);
        assert_eq!(ledger.state_for_path("/tmp/example.txt").expect("state").as_deref(), Some("protected"));
        drop(ledger);
        std::fs::remove_dir_all(root).expect("cleanup");
    }
}
