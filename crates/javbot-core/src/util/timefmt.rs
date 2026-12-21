use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use std::env;
use std::sync::Mutex;

pub const DEFAULT_TZ: &str = "Asia/Tokyo";

static OVERRIDE: Mutex<Option<String>> = Mutex::new(None);

pub fn tz_name() -> String {
    if let Ok(guard) = OVERRIDE.lock()
        && let Some(name) = guard.as_ref()
    {
        return name.clone();
    }
    let raw = env::var("DISPLAY_TZ").unwrap_or_else(|_| DEFAULT_TZ.to_string());
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        DEFAULT_TZ.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn tz() -> Tz {
    tz_name().parse::<Tz>().unwrap_or(Tz::Asia__Tokyo)
}

/// Explicitly configure display timezone (tests / unusual deployments).
pub fn configure(name: Option<&str>) {
    if let Ok(mut guard) = OVERRIDE.lock() {
        *guard = name.map(|s| s.to_string());
    }
}

pub fn reset() {
    if let Ok(mut guard) = OVERRIDE.lock() {
        *guard = None;
    }
}

pub fn now() -> DateTime<Tz> {
    Utc::now().with_timezone(&tz())
}

pub fn now_str(pattern: &str) -> String {
    format_dt(now(), pattern)
}

pub fn parse(value: &str) -> Option<DateTime<Utc>> {
    let text = value.trim();
    if text.is_empty() {
        return None;
    }
    let iso = text.replace('Z', "+00:00");
    if let Ok(dt) = DateTime::parse_from_rfc3339(&iso) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(dt) = DateTime::parse_from_str(&iso, "%Y-%m-%d %H:%M:%S%.f%:z") {
        return Some(dt.with_timezone(&Utc));
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(text, fmt) {
            return Some(Utc.from_utc_datetime(&naive));
        }
    }
    if let Ok(date) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return Some(Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0)?));
    }
    None
}

fn format_dt<T: TimeZone>(dt: DateTime<T>, pattern: &str) -> String
where
    T::Offset: std::fmt::Display,
{
    dt.format(pattern).to_string()
}

pub fn fmt(value: Option<&str>, pattern: &str) -> String {
    let Some(value) = value else {
        return String::new();
    };
    let raw = value.trim();
    if raw.is_empty() {
        return String::new();
    }
    if NaiveDate::parse_from_str(raw, "%Y-%m-%d").is_ok() {
        return raw.chars().take(10).collect();
    }
    let Some(parsed) = parse(raw) else {
        return raw.to_string();
    };
    format_dt(parsed.with_timezone(&tz()), pattern)
}

pub fn fmt_date(value: Option<&str>) -> String {
    fmt(value, "%Y-%m-%d")
}

pub fn fmt_datetime(value: Option<&str>) -> String {
    fmt(value, "%Y-%m-%d %H:%M")
}

pub fn now_local_date() -> NaiveDate {
    now().date_naive()
}

/// Calendar age in full years.
pub fn age_from_birth(birth_date: &str, today: NaiveDate) -> Option<i64> {
    let born = NaiveDate::parse_from_str(birth_date.trim(), "%Y-%m-%d").ok()?;
    let mut age = today.year() - born.year();
    if (today.month(), today.day()) < (born.month(), born.day()) {
        age -= 1;
    }
    if (0..=100).contains(&age) {
        Some(age as i64)
    } else {
        None
    }
}

pub fn format_utc_now_pattern(pattern: &str) -> String {
    format_dt(Utc::now().with_timezone(&tz()), pattern)
}

/// Used by quiet hours: local hour in display timezone.
pub fn local_hour(dt: DateTime<Utc>) -> u32 {
    dt.with_timezone(&tz()).hour()
}

pub fn offset_fallback() -> FixedOffset {
    FixedOffset::east_opt(9 * 3600).unwrap()
}
