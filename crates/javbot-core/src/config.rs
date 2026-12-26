use std::collections::HashSet;
use std::fmt;

#[derive(Clone)]
pub struct BotConfig {
    pub token: String,
    pub proxy_addr: String,
    pub sqlite_path: String,
    pub latest_limit: i64,
    pub top_limit: i64,
    pub send_latest_covers: bool,
    pub latest_cover_limit: i64,
    pub magnet_limit: i64,
    pub magnet_timeout: i64,
    pub magnet_cache_ttl: i64,
    pub magnet_source_timeout: i64,
    pub magnet_total_timeout: i64,
    pub magnet_stale_ttl: i64,
    pub profile_cache_ttl: i64,
    pub uncensored: bool,
    pub allowed_user_ids: HashSet<i64>,
    pub push_check_interval: i64,
    pub push_enabled_global: bool,
    pub push_batch_delay: i64,
    pub push_digest_enabled: bool,
    pub push_digest_interval: i64,
    pub push_magnet_check_interval: i64,
    pub push_magnet_watch_ttl: i64,
    pub push_quiet_enabled: bool,
    pub push_quiet_start: i64,
    pub push_quiet_end: i64,
    pub display_tz: String,
    pub admin_user_id: Option<i64>,
    pub log_level: String,
    pub i18n_default_language: String,
    pub rank_limit_default: i64,
    pub rank_page_default: i64,
    pub rank_cache_ttl: i64,
    pub rank_feature_avatars: bool,
    pub rank_avatar_limit: i64,
}

#[cfg(test)]
impl BotConfig {
    /// Minimal config for unit tests (Chinese default locale, no admin).
    pub fn test_default(sqlite_path: String) -> Self {
        Self {
            token: "test-token".to_string(),
            proxy_addr: String::new(),
            sqlite_path,
            latest_limit: 5,
            top_limit: 5,
            send_latest_covers: true,
            latest_cover_limit: 3,
            magnet_limit: 5,
            magnet_timeout: 20,
            magnet_cache_ttl: 300,
            magnet_source_timeout: 8,
            magnet_total_timeout: 18,
            magnet_stale_ttl: 86400,
            profile_cache_ttl: 1800,
            uncensored: false,
            allowed_user_ids: HashSet::new(),
            push_check_interval: 3600,
            push_enabled_global: false,
            push_batch_delay: 5,
            push_digest_enabled: true,
            push_digest_interval: 86400,
            push_magnet_check_interval: 14400,
            push_magnet_watch_ttl: 604800,
            push_quiet_enabled: true,
            push_quiet_start: 23,
            push_quiet_end: 8,
            display_tz: "Asia/Tokyo".to_string(),
            admin_user_id: None,
            log_level: "INFO".to_string(),
            i18n_default_language: "zh_CN".to_string(),
            rank_limit_default: 20,
            rank_page_default: 1,
            rank_cache_ttl: 900,
            rank_feature_avatars: false,
            rank_avatar_limit: 3,
        }
    }
}

impl fmt::Debug for BotConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BotConfig")
            .field("token", &"<redacted>")
            .field("proxy_addr", &self.proxy_addr)
            .field("sqlite_path", &self.sqlite_path)
            .field("latest_limit", &self.latest_limit)
            .field("top_limit", &self.top_limit)
            .field("uncensored", &self.uncensored)
            .field("i18n_default_language", &self.i18n_default_language)
            .field("admin_user_id", &self.admin_user_id)
            .finish_non_exhaustive()
    }
}

pub fn env_bool(key: &str, default: &str) -> bool {
    let raw = std::env::var(key).unwrap_or_else(|_| default.to_string());
    !matches!(raw.trim(), "0" | "false" | "False")
}

pub fn env_int(key: &str, default: &str) -> Result<i64, String> {
    let raw = std::env::var(key).unwrap_or_else(|_| default.to_string());
    raw.trim()
        .parse::<i64>()
        .map_err(|_| format!("环境变量 {key} 的值 '{raw}' 不是合法整数"))
}

impl BotConfig {
    pub fn from_env() -> Result<Self, String> {
        let token = std::env::var("TELEGRAM_BOT_TOKEN")
            .unwrap_or_default()
            .trim()
            .to_string();
        if token.is_empty() {
            return Err("Missing TELEGRAM_BOT_TOKEN".to_string());
        }
        let admin_raw = std::env::var("ADMIN_USER_ID")
            .unwrap_or_default()
            .trim()
            .to_string();
        let admin_user_id =
            if !admin_raw.is_empty() && admin_raw.chars().all(|c| c.is_ascii_digit()) {
                admin_raw.parse::<i64>().ok()
            } else {
                None
            };
        let display_tz_raw =
            std::env::var("DISPLAY_TZ").unwrap_or_else(|_| "Asia/Tokyo".to_string());
        let display_tz = display_tz_raw.trim();
        let display_tz = if display_tz.is_empty() {
            "Asia/Tokyo"
        } else {
            display_tz
        }
        .to_string();
        let allowed_user_ids = std::env::var("ALLOWED_USER_IDS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|part| {
                let v = part.trim();
                if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) {
                    v.parse::<i64>().ok()
                } else {
                    None
                }
            })
            .collect();
        let i18n_default_raw =
            std::env::var("I18N_DEFAULT_LANGUAGE").unwrap_or_else(|_| "zh_CN".to_string());
        let i18n_default = i18n_default_raw.trim();
        Ok(Self {
            token,
            proxy_addr: std::env::var("HTTP_PROXY")
                .unwrap_or_default()
                .trim()
                .to_string(),
            sqlite_path: std::env::var("SQLITE_PATH")
                .unwrap_or_else(|_| "data/javbot.db".to_string()),
            latest_limit: env_int("LATEST_LIMIT", "5")?,
            top_limit: env_int("TOP_LIMIT", "5")?,
            send_latest_covers: env_bool("SEND_LATEST_COVERS", "1"),
            latest_cover_limit: env_int("LATEST_COVER_LIMIT", "3")?,
            magnet_limit: env_int("MAGNET_LIMIT", "5")?,
            magnet_timeout: env_int("MAGNET_TIMEOUT", "20")?,
            magnet_cache_ttl: env_int("MAGNET_CACHE_TTL", "300")?,
            magnet_source_timeout: env_int("MAGNET_SOURCE_TIMEOUT", "8")?,
            magnet_total_timeout: env_int("MAGNET_TOTAL_TIMEOUT", "18")?,
            magnet_stale_ttl: env_int("MAGNET_STALE_TTL", "86400")?,
            profile_cache_ttl: env_int("PROFILE_CACHE_TTL", "1800")?,
            uncensored: env_bool("UNCENSORED", "0"),
            allowed_user_ids,
            push_check_interval: env_int("PUSH_CHECK_INTERVAL", "3600")?,
            push_enabled_global: env_bool("PUSH_ENABLED", "1"),
            push_batch_delay: env_int("PUSH_BATCH_DELAY", "5")?,
            push_digest_enabled: env_bool("PUSH_DIGEST_ENABLED", "1"),
            push_digest_interval: env_int("PUSH_DIGEST_INTERVAL", "86400")?,
            push_magnet_check_interval: env_int("PUSH_MAGNET_CHECK_INTERVAL", "14400")?,
            push_magnet_watch_ttl: env_int("PUSH_MAGNET_WATCH_TTL", "604800")?,
            push_quiet_enabled: env_bool("PUSH_QUIET_ENABLED", "1"),
            push_quiet_start: env_int("PUSH_QUIET_START", "23")?,
            push_quiet_end: env_int("PUSH_QUIET_END", "8")?,
            display_tz,
            admin_user_id,
            log_level: std::env::var("LOG_LEVEL")
                .unwrap_or_else(|_| "INFO".to_string())
                .to_uppercase(),
            i18n_default_language: if i18n_default.is_empty() {
                "zh_CN"
            } else {
                i18n_default
            }
            .to_string(),
            rank_limit_default: env_int("RANK_LIMIT_DEFAULT", "20")?,
            rank_page_default: env_int("RANK_PAGE_DEFAULT", "1")?,
            rank_cache_ttl: env_int("RANK_CACHE_TTL", "900")?,
            rank_feature_avatars: env_bool("RANK_FEATURE_AVATARS", "1"),
            rank_avatar_limit: env_int("RANK_AVATAR_LIMIT", "3")?,
        })
    }
}
