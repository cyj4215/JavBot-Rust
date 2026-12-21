use crate::config::BotConfig;
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const HEARTBEAT_MAX_AGE: Duration = Duration::from_secs(180);

pub fn heartbeat_path() -> PathBuf {
    std::env::var("HEALTHCHECK_HEARTBEAT")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_dir()
                .unwrap_or_default()
                .join("data")
                .join("heartbeat")
        })
}

pub fn write_heartbeat(path: Option<&Path>) {
    let target = path.map(PathBuf::from).unwrap_or_else(heartbeat_path);
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let tmp = PathBuf::from(format!("{}.tmp", target.display()));
    if fs::write(&tmp, format!("{now:.3}")).is_ok() {
        let _ = fs::rename(&tmp, &target);
    }
}

pub fn heartbeat_fresh(max_age: Duration, path: Option<&Path>) -> bool {
    let target = path.map(PathBuf::from).unwrap_or_else(heartbeat_path);
    let Ok(meta) = fs::metadata(&target) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    match SystemTime::now().duration_since(modified) {
        Ok(age) => age < max_age,
        Err(_) => true, // future mtime => negative age < max_age
    }
}

fn check_database(path: &str) -> bool {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
    let Ok(conn) = Connection::open_with_flags(path, flags) else {
        return false;
    };
    let _ = conn.busy_timeout(Duration::from_secs(2));
    conn.query_row("SELECT 1 FROM users LIMIT 1", [], |row| {
        row.get::<_, i64>(0)
    })
    .ok();
    if conn
        .query_row("SELECT 1 FROM profile_cache LIMIT 1", [], |row| {
            row.get::<_, i64>(0)
        })
        .is_err()
    {
        // empty table returns QueryReturnedNoRows; distinguish schema errors by checking prepare
        if conn.prepare("SELECT 1 FROM profile_cache LIMIT 1").is_err() {
            return false;
        }
    }
    !conn.prepare("SELECT 1 FROM users LIMIT 1").is_err()
}

pub fn check() -> (bool, String) {
    let config = match BotConfig::from_env() {
        Ok(c) => c,
        Err(exc) => return (false, format!("config error: {exc}")),
    };
    if !check_database(&config.sqlite_path) {
        return (false, "sqlite unavailable".to_string());
    }
    if !heartbeat_fresh(HEARTBEAT_MAX_AGE, None) {
        return (false, "heartbeat stale".to_string());
    }
    (true, "ok".to_string())
}
