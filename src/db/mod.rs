//! Bundled SQLite persistence layer (`PulseDb`) for playtime tracking, image/asset caching,
//! and offline dashboard snapshots.

pub mod cache;
pub mod playtime;

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::models::DashboardData;
pub use crate::models::SnapshotInput;

/// Default maximum total bytes retained in `image_cache` (64 MiB).
pub const DEFAULT_IMAGE_CACHE_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Default image cache TTL in seconds (7 days).
pub const DEFAULT_IMAGE_CACHE_TTL_SECS: i64 = 7 * 24 * 60 * 60;
/// Current SQLite `PRAGMA user_version` schema revision.
pub const CURRENT_SCHEMA_VERSION: i32 = 1;

const BUSY_TIMEOUT_MS: u64 = 5_000;

const MIGRATION_V1_SQL: &str = "
CREATE TABLE IF NOT EXISTS playtime_snapshots (
    steam_id TEXT NOT NULL,
    app_id INTEGER NOT NULL CHECK (app_id > 0),
    game_name TEXT NOT NULL,
    playtime_forever_min INTEGER NOT NULL CHECK (playtime_forever_min >= 0),
    updated_at_utc INTEGER NOT NULL,
    pending_dip_min INTEGER CHECK (pending_dip_min IS NULL OR pending_dip_min >= 0),
    pending_dip_count INTEGER NOT NULL DEFAULT 0 CHECK (pending_dip_count >= 0),
    PRIMARY KEY (steam_id, app_id)
);

CREATE TABLE IF NOT EXISTS tracking_meta (
    steam_id TEXT PRIMARY KEY,
    baseline_initialized_at_utc INTEGER NOT NULL,
    baseline_date_local TEXT NOT NULL,
    last_poll_utc INTEGER NOT NULL,
    last_poll_offset_secs INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS daily_playtime (
    steam_id TEXT NOT NULL,
    date_local TEXT NOT NULL,
    app_id INTEGER NOT NULL CHECK (app_id > 0),
    game_name TEXT NOT NULL,
    minutes INTEGER NOT NULL CHECK (minutes >= 0),
    PRIMARY KEY (steam_id, date_local, app_id)
);

CREATE TABLE IF NOT EXISTS image_cache (
    key TEXT PRIMARY KEY,
    bytes BLOB NOT NULL,
    content_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    fetched_at_utc INTEGER NOT NULL,
    last_accessed_utc INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_image_cache_lru
    ON image_cache (last_accessed_utc ASC, key ASC);

CREATE TABLE IF NOT EXISTS resolved_asset_urls (
    app_id INTEGER PRIMARY KEY CHECK (app_id > 0),
    url TEXT NOT NULL,
    resolved_at_utc INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS snapshot_cache (
    steam_id TEXT PRIMARY KEY,
    payload_json TEXT NOT NULL,
    updated_at_utc INTEGER NOT NULL
);
";

/// Errors returned by SQLite storage, cache, and playtime tracking operations.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("Database filesystem I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Dashboard snapshot JSON error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("Invalid database input: {0}")]
    InvalidInput(String),

    #[error("Corrupted database record: {0}")]
    CorruptData(String),

    #[error("Unsupported database schema version {found} (max supported: {supported})")]
    UnsupportedSchemaVersion { found: i32, supported: i32 },
}

/// Embedded SQLite handle for RustGameLauncher caching and daily playtime delta tracking.
#[derive(Debug)]
pub struct PulseDb {
    pub(crate) conn: Connection,
    pub(crate) image_cache_max_bytes: u64,
}

impl PulseDb {
    /// Opens or creates the SQLite database at `path`, creating missing parent directories,
    /// applying WAL + `busy_timeout = 5000` pragmas, and running idempotent schema migrations.
    pub fn open(path: &Path) -> Result<Self, DbError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let mut conn = Connection::open(path)?;
        // Set busy_timeout BEFORE PRAGMA journal_mode = WAL so initial lock contention waits cleanly.
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -256;
             PRAGMA mmap_size = 0;
             PRAGMA journal_size_limit = 2097152;
             PRAGMA foreign_keys = ON;",
        )?;

        migrate(&mut conn)?;

        Ok(Self {
            conn,
            image_cache_max_bytes: DEFAULT_IMAGE_CACHE_MAX_BYTES,
        })
    }

    /// Opens an isolated in-memory SQLite database with all schema migrations applied.
    pub fn open_in_memory() -> Result<Self, DbError> {
        let mut conn = Connection::open_in_memory()?;
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;

        migrate(&mut conn)?;

        Ok(Self {
            conn,
            image_cache_max_bytes: DEFAULT_IMAGE_CACHE_MAX_BYTES,
        })
    }

    /// Builder override for the maximum total byte cap of `image_cache`.
    #[must_use]
    pub const fn with_image_cache_max_bytes(mut self, max_bytes: u64) -> Self {
        self.image_cache_max_bytes = max_bytes;
        self
    }

    /// Updates the maximum total byte cap enforced on subsequent `image_cache` writes.
    pub fn set_image_cache_max_bytes(&mut self, max_bytes: u64) {
        self.image_cache_max_bytes = max_bytes;
    }

    /// Returns the configured maximum total byte cap for `image_cache`.
    #[must_use]
    pub const fn image_cache_max_bytes(&self) -> u64 {
        self.image_cache_max_bytes
    }

    /// Returns the current SQLite `PRAGMA user_version`.
    pub fn schema_version(&self) -> Result<i32, DbError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    /// Returns the active SQLite `PRAGMA journal_mode` normalized to lowercase.
    pub fn journal_mode(&self) -> Result<String, DbError> {
        let mode: String = self
            .conn
            .pragma_query_value(None, "journal_mode", |row| row.get(0))?;
        Ok(mode.to_ascii_lowercase())
    }

    /// Flushes and truncates the WAL journal into the main database file.
    pub fn checkpoint_wal(&self) -> Result<(), DbError> {
        self.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    /// Releases non-essential SQLite page-cache and pager heap memory.
    pub fn shrink_memory(&self) -> Result<(), DbError> {
        self.conn.execute_batch("PRAGMA shrink_memory;")?;
        Ok(())
    }

    /// Retrieves the last-known cached [`DashboardData`] for `steam_id64`, returning it verbatim.
    pub fn get_cached_dashboard(&self, steam_id64: u64) -> Result<Option<DashboardData>, DbError> {
        let steam_id = steam_id64.to_string();
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT payload_json FROM snapshot_cache WHERE steam_id = ?1",
                params![steam_id],
                |row| row.get(0),
            )
            .optional()?;

        match json {
            Some(payload) => Ok(Some(serde_json::from_str::<DashboardData>(&payload)?)),
            None => Ok(None),
        }
    }

    /// Persists `data` as the last-known offline fallback dashboard snapshot for `steam_id64`.
    pub fn put_cached_dashboard(
        &mut self,
        steam_id64: u64,
        data: &DashboardData,
        now_utc: i64,
    ) -> Result<(), DbError> {
        let steam_id = steam_id64.to_string();
        let payload_json = serde_json::to_string(data)?;

        self.conn.execute(
            "INSERT INTO snapshot_cache (steam_id, payload_json, updated_at_utc)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(steam_id) DO UPDATE SET
                 payload_json = excluded.payload_json,
                 updated_at_utc = excluded.updated_at_utc",
            params![steam_id, payload_json, now_utc],
        )?;
        Ok(())
    }
}

fn migrate(conn: &mut Connection) -> Result<(), DbError> {
    let version: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > CURRENT_SCHEMA_VERSION {
        return Err(DbError::UnsupportedSchemaVersion {
            found: version,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    if version == CURRENT_SCHEMA_VERSION {
        return Ok(());
    }

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let tx_version: i32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if tx_version > CURRENT_SCHEMA_VERSION {
        return Err(DbError::UnsupportedSchemaVersion {
            found: tx_version,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    if tx_version < 1 {
        tx.execute_batch(MIGRATION_V1_SQL)?;
        tx.pragma_update(None, "user_version", 1_i32)?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use tempfile::TempDir;

    use crate::ui::demo_dashboard_data;

    use super::*;

    #[test]
    fn open_creates_parent_dirs_and_sets_wal_pragmas() {
        let dir = TempDir::new().unwrap();
        let db_path = dir
            .path()
            .join("nested")
            .join("deep")
            .join("steam_pulse.db");

        let db = PulseDb::open(&db_path).unwrap();
        assert!(db_path.exists());
        assert_eq!(db.journal_mode().unwrap(), "wal");
        assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);

        let foreign_keys: i64 = db
            .conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        let busy_timeout: i64 = db
            .conn
            .pragma_query_value(None, "busy_timeout", |r| r.get(0))
            .unwrap();
        let synchronous: i64 = db
            .conn
            .pragma_query_value(None, "synchronous", |r| r.get(0))
            .unwrap();

        assert_eq!(foreign_keys, 1);
        assert_eq!(busy_timeout, 5_000);
        assert_eq!(synchronous, 1); // NORMAL
    }

    #[test]
    fn reopen_is_idempotent_and_preserves_data() {
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("steam_pulse.db");
        let sid = 76_561_197_960_435_530_u64;
        let dash = demo_dashboard_data();
        let t0 = chrono::Utc
            .with_ymd_and_hms(2026, 12, 27, 10, 0, 0)
            .unwrap();

        {
            let mut db = PulseDb::open(&db_path).unwrap();
            db.put_cached_image("cover:1145350", b"png-bytes", "image/png", 1_000)
                .unwrap();
            db.put_resolved_asset_url(1_145_350, "https://cdn.example/hades2.jpg", 1_000)
                .unwrap();
            db.put_cached_dashboard(sid, &dash, 1_000).unwrap();
            db.record_playtime_snapshot(
                sid,
                t0,
                0,
                &[SnapshotInput {
                    app_id: 1_145_350,
                    name: "Hades II".to_owned(),
                    playtime_forever_mins: 500,
                }],
            )
            .unwrap();
            db.checkpoint_wal().unwrap();
        }

        // Reopen twice and verify schema version & all persisted rows remain intact.
        for _ in 0..2 {
            let db = PulseDb::open(&db_path).unwrap();
            assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
            assert_eq!(
                db.get_cached_image("cover:1145350", 1_010, 3_600).unwrap(),
                Some(b"png-bytes".to_vec())
            );
            assert_eq!(
                db.get_resolved_asset_url(1_145_350).unwrap().as_deref(),
                Some("https://cdn.example/hades2.jpg")
            );
            assert_eq!(db.get_cached_dashboard(sid).unwrap(), Some(dash.clone()));
            let history = db.query_last_14_days(sid, t0.date_naive()).unwrap();
            assert_eq!(history.tracked_days_count, 1);
        }
    }

    #[test]
    fn unsupported_future_schema_version_fails() {
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("future.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "user_version", 99_i32).unwrap();
        }

        let err = PulseDb::open(&db_path).unwrap_err();
        assert!(matches!(
            err,
            DbError::UnsupportedSchemaVersion {
                found: 99,
                supported: CURRENT_SCHEMA_VERSION,
            }
        ));
    }

    #[test]
    fn open_in_memory_runs_migrations() {
        let db = PulseDb::open_in_memory().unwrap();
        assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);

        let mut stmt = db
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name ASC")
            .unwrap();
        let tables: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        for required in [
            "daily_playtime",
            "image_cache",
            "playtime_snapshots",
            "resolved_asset_urls",
            "snapshot_cache",
            "tracking_meta",
        ] {
            assert!(
                tables.iter().any(|t| t == required),
                "missing table {required} in {tables:?}"
            );
        }
    }

    #[test]
    fn snapshot_cache_roundtrip_and_isolation() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let sid1 = 76_561_197_960_265_728_u64;
        let sid2 = 76_561_197_960_265_729_u64;
        let unknown = 76_561_197_960_265_730_u64;

        let mut dash1 = demo_dashboard_data();
        dash1.is_cached_stale = false;

        let mut dash2 = demo_dashboard_data();
        dash2.profile.steam_id64 = sid2;
        dash2.profile.persona_name = "SecondPlayer".to_owned();
        dash2.is_cached_stale = true;

        db.put_cached_dashboard(sid1, &dash1, 1_000).unwrap();
        db.put_cached_dashboard(sid2, &dash2, 1_005).unwrap();

        assert_eq!(db.get_cached_dashboard(sid1).unwrap(), Some(dash1));
        assert_eq!(db.get_cached_dashboard(sid2).unwrap(), Some(dash2.clone()));
        assert_eq!(db.get_cached_dashboard(unknown).unwrap(), None);

        // Overwrite replaces cleanly.
        let mut dash2_updated = dash2;
        dash2_updated.profile.persona_name = "UpdatedPlayer".to_owned();
        dash2_updated.is_cached_stale = false;
        db.put_cached_dashboard(sid2, &dash2_updated, 2_000)
            .unwrap();
        assert_eq!(db.get_cached_dashboard(sid2).unwrap(), Some(dash2_updated));
    }
}
