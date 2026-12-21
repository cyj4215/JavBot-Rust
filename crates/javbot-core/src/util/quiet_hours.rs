use crate::config::BotConfig;
use crate::util::timefmt;
use chrono::{DateTime, Utc};

pub fn in_quiet_hours(now: Option<DateTime<Utc>>, start: i64, end: i64) -> bool {
    let start_h = start.rem_euclid(24);
    let end_h = end.rem_euclid(24);
    if start_h == end_h {
        return false;
    }
    let moment = now.unwrap_or_else(Utc::now);
    let hour = timefmt::local_hour(moment) as i64;
    if start_h < end_h {
        start_h <= hour && hour < end_h
    } else {
        hour >= start_h || hour < end_h
    }
}

pub fn quiet_now(config: &BotConfig, now: Option<DateTime<Utc>>) -> bool {
    if !config.push_quiet_enabled {
        return false;
    }
    in_quiet_hours(now, config.push_quiet_start, config.push_quiet_end)
}
