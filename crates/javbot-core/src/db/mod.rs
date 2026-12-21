pub mod favorites;
pub mod search_cache;

use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use favorites::FavoritesManager;
pub use search_cache::SearchCacheManager;

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS users (
    user_id INTEGER PRIMARY KEY,
    username TEXT,
    first_name TEXT,
    last_name TEXT,
    created_at TEXT DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS favorites (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    actress_name TEXT COLLATE NOCASE NOT NULL,
    actress_id TEXT,
    actress_data TEXT,
    created_at TEXT DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(user_id),
    UNIQUE (user_id, actress_name)
);

CREATE TABLE IF NOT EXISTS favorite_queries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    actress_name TEXT COLLATE NOCASE NOT NULL,
    query_time TEXT DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(user_id)
);

CREATE INDEX IF NOT EXISTS idx_fq_user ON favorite_queries (user_id);
CREATE INDEX IF NOT EXISTS idx_fq_time ON favorite_queries (query_time);
CREATE INDEX IF NOT EXISTS idx_fq_user_actress_time ON favorite_queries (user_id, actress_name, query_time);

CREATE TABLE IF NOT EXISTS actress_works (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actress_name TEXT COLLATE NOCASE NOT NULL,
    av_id TEXT COLLATE NOCASE NOT NULL,
    title TEXT,
    date TEXT,
    url TEXT,
    img TEXT,
    created_at TEXT DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (actress_name, av_id)
);

CREATE INDEX IF NOT EXISTS idx_aw_date ON actress_works (date);

CREATE TABLE IF NOT EXISTS user_push_settings (
    user_id INTEGER PRIMARY KEY,
    push_enabled INTEGER DEFAULT 1,
    push_mode TEXT NOT NULL DEFAULT 'instant',
    last_check TEXT DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(user_id)
);

CREATE INDEX IF NOT EXISTS idx_ups_last_check ON user_push_settings (last_check);
CREATE INDEX IF NOT EXISTS idx_ups_push_enabled ON user_push_settings (push_enabled);

CREATE TABLE IF NOT EXISTS user_settings (
    user_id INTEGER PRIMARY KEY,
    language TEXT DEFAULT 'zh_CN',
    updated_at TEXT DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(user_id)
);

CREATE TABLE IF NOT EXISTS tracking_stats (
    stat_key TEXT COLLATE NOCASE PRIMARY KEY,
    stat_value INTEGER DEFAULT 0,
    updated_at TEXT DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS user_seen_works (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    av_id TEXT COLLATE NOCASE NOT NULL,
    actress_name TEXT COLLATE NOCASE NOT NULL,
    created_at TEXT DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(user_id),
    UNIQUE (user_id, av_id)
);

CREATE INDEX IF NOT EXISTS idx_usw_created ON user_seen_works (created_at);

CREATE TABLE IF NOT EXISTS push_outbox (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    av_id TEXT COLLATE NOCASE NOT NULL,
    work TEXT,
    push_mode TEXT NOT NULL,
    digest_released INTEGER NOT NULL DEFAULT 0,
    enqueued_at REAL NOT NULL DEFAULT 0,
    next_attempt_at REAL NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    lease_token TEXT,
    lease_expires_at REAL NOT NULL DEFAULT 0,
    last_error TEXT,
    permanently_failed INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY (user_id) REFERENCES users(user_id),
    UNIQUE (user_id, av_id)
);

CREATE INDEX IF NOT EXISTS idx_push_outbox_due ON push_outbox (next_attempt_at, id)
    WHERE permanently_failed = 0;

CREATE TABLE IF NOT EXISTS push_rate_limits (
    user_id INTEGER PRIMARY KEY,
    retry_after_until REAL NOT NULL,
    FOREIGN KEY (user_id) REFERENCES users(user_id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS push_outbox_sources (
    outbox_id INTEGER NOT NULL,
    source_type TEXT NOT NULL,
    source_id TEXT COLLATE NOCASE NOT NULL,
    FOREIGN KEY (outbox_id) REFERENCES push_outbox(id) ON DELETE CASCADE,
    PRIMARY KEY (outbox_id, source_type, source_id)
);

CREATE TABLE IF NOT EXISTS push_magnet_pending (
    user_id INTEGER NOT NULL,
    av_id TEXT COLLATE NOCASE NOT NULL,
    actress_name TEXT COLLATE NOCASE NOT NULL,
    work TEXT,
    first_seen REAL NOT NULL DEFAULT 0,
    last_checked REAL NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, av_id),
    FOREIGN KEY (user_id) REFERENCES users(user_id)
);

CREATE INDEX IF NOT EXISTS idx_pmp_first_seen ON push_magnet_pending (first_seen);

CREATE TABLE IF NOT EXISTS user_series_subscriptions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    series_id TEXT COLLATE NOCASE NOT NULL,
    series_name TEXT NOT NULL,
    created_at TEXT DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(user_id),
    UNIQUE (user_id, series_id)
);

CREATE TABLE IF NOT EXISTS name_resolutions (
    query_key TEXT COLLATE NOCASE PRIMARY KEY,
    matched_name TEXT,
    star_name TEXT COLLATE NOCASE,
    star_id TEXT,
    suggestions TEXT,
    expires_at TEXT NOT NULL,
    updated_at TEXT DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS profile_cache (
    query_key TEXT COLLATE NOCASE NOT NULL,
    star_name TEXT COLLATE NOCASE NOT NULL,
    latest_limit INTEGER NOT NULL,
    top_limit INTEGER NOT NULL,
    uncensored INTEGER NOT NULL,
    profile TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    updated_at TEXT DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (query_key)
);

CREATE INDEX IF NOT EXISTS idx_pc_star ON profile_cache (star_name);
CREATE INDEX IF NOT EXISTS idx_favorites_page ON favorites (user_id, created_at DESC, id DESC);
"#;

#[derive(Clone, Debug)]
pub struct Database {
    pub path: PathBuf,
}

fn open_connection(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    Ok(conn)
}

impl Database {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn initialize(&self) -> rusqlite::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        let mut conn = open_connection(&self.path)?;
        let tx = conn.transaction()?;
        tx.execute_batch(SCHEMA)?;
        let has_enqueued_at: bool = {
            let mut stmt = tx.prepare("PRAGMA table_info(push_outbox)")?;
            let cols: Vec<String> = stmt
                .query_map([], |row| row.get::<_, String>(1))?
                .filter_map(|r| r.ok())
                .collect();
            cols.iter().any(|c| c == "enqueued_at")
        };
        if !has_enqueued_at {
            tx.execute(
                "ALTER TABLE push_outbox ADD COLUMN enqueued_at REAL NOT NULL DEFAULT 0",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub async fn run<T, F>(&self, operation: F) -> rusqlite::Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let mut conn = open_connection(&path)?;
            operation(&mut conn)
        })
        .await
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?
    }
}
