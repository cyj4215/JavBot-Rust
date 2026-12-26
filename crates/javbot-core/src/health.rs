use parking_lot::Mutex;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, LazyLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::Subscriber;
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Context, Layer};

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

const ERROR_RING_MAX: usize = 50;
const ALERT_WINDOW_SECS: f64 = 600.0;
const ALERT_THRESHOLD: usize = 5;
const ALERT_COOLDOWN_SECS: f64 = 1800.0;

static ERROR_RING: LazyLock<Mutex<VecDeque<ErrorEntry>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));
static LAST_ALERT_TS: LazyLock<Mutex<f64>> = LazyLock::new(|| Mutex::new(0.0));
pub type AlertSender = Arc<dyn Fn(String) + Send + Sync>;
static ALERT_SENDER: LazyLock<Mutex<Option<AlertSender>>> = LazyLock::new(|| Mutex::new(None));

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

/// Configure the async alert receiver (usually the admin Telegram chat).
pub fn set_alert_sender(sender: Option<AlertSender>) {
    *ALERT_SENDER.lock() = sender;
}

fn maybe_send_alert(now: f64) {
    let sender = ALERT_SENDER.lock().clone();
    let Some(sender) = sender else {
        return;
    };
    let payload = {
        let ring = ERROR_RING.lock();
        let recent_count = ring
            .iter()
            .filter(|entry| now - entry.ts <= ALERT_WINDOW_SECS)
            .count();
        if recent_count < ALERT_THRESHOLD {
            return;
        }
        let mut last = LAST_ALERT_TS.lock();
        if now - *last < ALERT_COOLDOWN_SECS {
            return;
        }
        *last = now;
        let mut recent: Vec<String> = ring
            .iter()
            .rev()
            .take(3)
            .map(|entry| entry.message.clone())
            .collect();
        recent.reverse();
        format!(
            "检测到持续错误（10 分钟内 ≥5 条 ERROR）\n{}",
            recent.join("\n")
        )
    };
    sender(payload);
}

pub fn record_error(message: impl Into<String>) {
    let msg = message.into();
    let now = now_ts();
    {
        let mut ring = ERROR_RING.lock();
        if ring.len() >= ERROR_RING_MAX {
            ring.pop_front();
        }
        ring.push_back(ErrorEntry {
            message: msg,
            ts: now,
        });
    }
    maybe_send_alert(now);
}

pub fn recent_errors(n: usize) -> Vec<String> {
    let ring = ERROR_RING.lock();
    let start = ring.len().saturating_sub(n);
    ring.iter().skip(start).map(|e| e.message.clone()).collect()
}

#[derive(Default)]
struct ErrorVisitor {
    message: Option<String>,
    fields: Vec<String>,
}

impl Visit for ErrorVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let rendered = format!("{value:?}");
        if field.name() == "message" {
            self.message = Some(rendered);
        } else {
            self.fields.push(format!("{}={}", field.name(), rendered));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = Some(value.to_string());
        } else {
            self.fields.push(format!("{}={}", field.name(), value));
        }
    }
}

/// Tracing layer that feeds every ERROR event into the in-memory ring buffer.
pub struct ErrorRingLayer;

impl<S> Layer<S> for ErrorRingLayer
where
    S: Subscriber + for<'lookup> tracing_subscriber::registry::LookupSpan<'lookup>,
{
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        if *event.metadata().level() != tracing::Level::ERROR {
            return;
        }
        let mut visitor = ErrorVisitor::default();
        event.record(&mut visitor);
        let mut parts = Vec::new();
        if let Some(message) = visitor.message
            && !message.is_empty()
        {
            parts.push(message);
        }
        parts.extend(visitor.fields);
        let text = if parts.is_empty() {
            event.metadata().name().to_string()
        } else {
            parts.join(" ")
        };
        record_error(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_ring_alerts_admin_at_threshold_and_respects_cooldown() {
        ERROR_RING.lock().clear();
        *LAST_ALERT_TS.lock() = 0.0;
        let alerts = Arc::new(Mutex::new(Vec::<String>::new()));
        let captured = alerts.clone();
        let sender: AlertSender = Arc::new(move |text| captured.lock().push(text));
        set_alert_sender(Some(sender));

        for index in 0..4 {
            record_error(format!("err {index}"));
        }
        assert!(alerts.lock().is_empty());
        record_error("err 4");
        let sent = alerts.lock().clone();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].contains("10 分钟内 ≥5 条 ERROR"));
        assert!(sent[0].contains("err 4"));
        record_error("err 5");
        assert_eq!(alerts.lock().len(), 1);

        set_alert_sender(None);
        ERROR_RING.lock().clear();
        *LAST_ALERT_TS.lock() = 0.0;

        {
            use tracing_subscriber::layer::SubscriberExt;
            let subscriber = tracing_subscriber::registry().with(ErrorRingLayer);
            tracing::subscriber::with_default(subscriber, || {
                tracing::error!(stage = "test", "boom from tracing");
            });
        }
        let recent = recent_errors(1);
        assert_eq!(recent.len(), 1);
        assert!(recent[0].contains("boom from tracing"));
        assert!(recent[0].contains("stage=test"));
        ERROR_RING.lock().clear();
    }
}
