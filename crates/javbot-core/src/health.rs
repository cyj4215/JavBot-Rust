use parking_lot::Mutex;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceStatusEntry {
    pub source: String,
    pub ts: f64,
    pub error: Option<String>,
}

static SOURCE_STATUS: LazyLock<Mutex<BTreeMap<String, (f64, Option<String>)>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

#[derive(Debug, Clone)]
pub struct ErrorEntry {
    pub message: String,
    pub ts: f64,
}

static ERROR_RING: LazyLock<Mutex<VecDeque<ErrorEntry>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));

pub fn source_ok(source: &str) {
    SOURCE_STATUS
        .lock()
        .insert(source.to_string(), (now_ts(), None));
}

pub fn source_fail(source: &str, error: impl Into<String>) {
    let err: String = error.into();
    let truncated: String = err.chars().take(200).collect();
    SOURCE_STATUS
        .lock()
        .insert(source.to_string(), (now_ts(), Some(truncated)));
}

pub fn source_snapshot() -> Vec<SourceStatusEntry> {
    SOURCE_STATUS
        .lock()
        .iter()
        .map(|(source, (ts, error))| SourceStatusEntry {
            source: source.clone(),
            ts: *ts,
            error: error.clone(),
        })
        .collect()
}

pub fn record_error(message: impl Into<String>) {
    let mut ring = ERROR_RING.lock();
    if ring.len() >= 50 {
        ring.pop_front();
    }
    let msg = message.into();
    tracing::error!("{}", msg);
    ring.push_back(ErrorEntry {
        message: msg,
        ts: now_ts(),
    });
}

pub fn recent_errors(n: usize) -> Vec<String> {
    let ring = ERROR_RING.lock();
    let start = ring.len().saturating_sub(n);
    ring.iter().skip(start).map(|e| e.message.clone()).collect()
}
