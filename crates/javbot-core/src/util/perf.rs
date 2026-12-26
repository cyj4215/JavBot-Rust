use chrono::Utc;
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, LazyLock};
use std::time::Instant;

#[derive(Debug, Clone, Default)]
pub struct InteractionTrace {
    pub action: String,
    pub user_id: Option<i64>,
    pub started: Option<Instant>,
    pub stages: BTreeMap<String, f64>,
}

impl InteractionTrace {
    pub fn new(action: impl Into<String>, user_id: Option<i64>) -> Self {
        Self {
            action: action.into(),
            user_id,
            started: Some(Instant::now()),
            stages: BTreeMap::new(),
        }
    }
    pub fn add(&mut self, name: &str, seconds: f64) {
        *self.stages.entry(name.to_string()).or_insert(0.0) += seconds;
    }
    pub fn elapsed_ms(&self) -> f64 {
        self.started
            .map(|s| s.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }
}

tokio::task_local! {
    static CURRENT_TRACE: Arc<Mutex<InteractionTrace>>;
}

struct StageGuard {
    name: &'static str,
    started: Instant,
}

impl Drop for StageGuard {
    fn drop(&mut self) {
        let seconds = self.started.elapsed().as_secs_f64();
        let _ = CURRENT_TRACE.try_with(|trace| {
            trace.lock().add(self.name, seconds);
        });
    }
}

/// Run an update inside a fresh interaction trace and publish its summary when done.
pub async fn trace_update<F, Fut, T>(action: &str, user_id: Option<i64>, f: F) -> T
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = T>,
{
    let trace = Arc::new(Mutex::new(InteractionTrace::new(action, user_id)));
    let recorded = trace.clone();
    let result = CURRENT_TRACE.scope(trace, f()).await;
    let finished = recorded.lock().clone();
    record(finished);
    result
}

/// Time one named stage within the current interaction trace (no-op outside a trace).
pub async fn stage<F, T>(name: &'static str, future: F) -> T
where
    F: Future<Output = T>,
{
    let _guard = StageGuard {
        name,
        started: Instant::now(),
    };
    future.await
}

/// Low-cardinality action name for a callback query.
pub fn describe_callback(data: Option<&str>) -> String {
    let prefix = data.unwrap_or("").trim().split(':').next().unwrap_or("");
    let valid = !prefix.is_empty()
        && prefix.is_ascii()
        && (prefix.as_bytes()[0].is_ascii_alphabetic() || prefix.as_bytes()[0] == b'_')
        && prefix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    if valid {
        format!("cb:{prefix}")
    } else {
        "cb".to_string()
    }
}

/// Low-cardinality action name for a message update (command name or text).
pub fn describe_message(text: Option<&str>) -> String {
    let stripped = text.unwrap_or("").trim();
    if !stripped.starts_with('/') {
        return "text".to_string();
    }
    let head = stripped
        .split_whitespace()
        .next()
        .unwrap_or("")
        .split('@')
        .next()
        .unwrap_or("");
    if head.starts_with('/') {
        format!("cmd:{head}")
    } else {
        "text".to_string()
    }
}

#[derive(Debug, Clone)]
struct RecordedTrace {
    action: String,
    total_ms: f64,
    stages: BTreeMap<String, f64>,
}

#[derive(Serialize)]
pub struct PerfSnapshot {
    pub samples: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    pub slow: usize,
    pub by_action: BTreeMap<String, ActionStats>,
    pub stages_ms: BTreeMap<String, StageStats>,
}

#[derive(Serialize)]
pub struct ActionStats {
    pub samples: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
}

#[derive(Serialize)]
pub struct StageStats {
    pub count: usize,
    pub avg_ms: f64,
}

static RECENT: LazyLock<Mutex<VecDeque<RecordedTrace>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));

fn slow_ms() -> f64 {
    std::env::var("PERF_SLOW_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500.0)
}

pub fn record(trace: InteractionTrace) {
    let total = trace.elapsed_ms();
    let rec = RecordedTrace {
        action: trace.action.clone(),
        total_ms: total,
        stages: trace.stages.clone(),
    };
    {
        let mut recent = RECENT.lock();
        if recent.len() >= 300 {
            recent.pop_front();
        }
        recent.push_back(rec);
    }
    let detail = trace
        .stages
        .iter()
        .map(|(name, seconds)| format!("{name}={:.0}ms", seconds * 1000.0))
        .collect::<Vec<_>>()
        .join(" ");
    if total >= slow_ms() {
        tracing::warn!(action = %trace.action, user = ?trace.user_id, total_ms = format!("{:.0}", total), stages = %detail, "slow interaction");
    } else {
        tracing::debug!(action = %trace.action, user = ?trace.user_id, total_ms = format!("{:.0}", total), stages = %detail, "interaction");
    }
}

fn percentile(values: &mut [f64], fraction: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = ((fraction * values.len() as f64).ceil() as usize).saturating_sub(1);
    values[idx.min(values.len() - 1)]
}

pub fn snapshot() -> PerfSnapshot {
    let recent: Vec<RecordedTrace> = RECENT.lock().iter().cloned().collect();
    let totals: Vec<f64> = recent.iter().map(|t| t.total_ms).collect();
    let p50 = percentile(&mut totals.clone(), 0.5);
    let p95 = percentile(&mut totals.clone(), 0.95);
    let max = totals.iter().cloned().fold(0.0, f64::max);
    let slow = totals.iter().filter(|t| **t >= slow_ms()).count();
    let mut by_action = BTreeMap::new();
    let actions: std::collections::BTreeSet<String> =
        recent.iter().map(|t| t.action.clone()).collect();
    for action in actions {
        let mut vals: Vec<f64> = recent
            .iter()
            .filter(|t| t.action == action)
            .map(|t| t.total_ms)
            .collect();
        let samples = vals.len();
        by_action.insert(
            action,
            ActionStats {
                samples,
                p50_ms: percentile(&mut vals.clone(), 0.5),
                p95_ms: percentile(&mut vals, 0.95),
            },
        );
    }
    let mut stage_vals: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for trace in &recent {
        for (name, secs) in &trace.stages {
            stage_vals
                .entry(name.clone())
                .or_default()
                .push(secs * 1000.0);
        }
    }
    let stages_ms = stage_vals
        .into_iter()
        .map(|(name, vals)| {
            let count = vals.len();
            let avg_ms = if count > 0 {
                vals.iter().sum::<f64>() / count as f64
            } else {
                0.0
            };
            (name, StageStats { count, avg_ms })
        })
        .collect();
    PerfSnapshot {
        samples: recent.len(),
        p50_ms: p50,
        p95_ms: p95,
        max_ms: max,
        slow,
        by_action,
        stages_ms,
    }
}

pub fn _now_ts() -> i64 {
    Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_actions_are_low_cardinality() {
        assert_eq!(describe_callback(Some("act:foo")), "cb:act");
        assert_eq!(describe_callback(Some("nav:page:menu")), "cb:nav");
        assert_eq!(describe_callback(Some("bad-prefix:x")), "cb");
        assert_eq!(describe_callback(Some("中文:data")), "cb");
        assert_eq!(describe_callback(None), "cb");
        assert_eq!(describe_message(Some("/start@mybot hi")), "cmd:/start");
        assert_eq!(describe_message(Some("/s 三上悠亚")), "cmd:/s");
        assert_eq!(describe_message(Some("hello")), "text");
        assert_eq!(describe_message(None), "text");
    }

    #[tokio::test]
    async fn trace_update_records_total_and_stage_timings() {
        let before = snapshot().samples;
        let value = trace_update("cmd:/test", Some(42), || async {
            stage("data", async {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                "ok"
            })
            .await
        })
        .await;
        assert_eq!(value, "ok");
        let snap = snapshot();
        assert!(snap.samples > before);
        assert!(snap.by_action.contains_key("cmd:/test"));
        assert!(snap.stages_ms.contains_key("data"));
    }
}
