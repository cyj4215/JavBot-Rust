use chrono::{TimeZone, Utc};
use javbot_core::cache::TtlCache;
use javbot_core::callback::CallbackStore;
use javbot_core::config::BotConfig;
use javbot_core::db::FavoritesManager;
use javbot_core::db::favorites::PushSettings;
use javbot_core::models::MagnetLink;
use javbot_core::util::av_code::{MagnetFilters, extract_av_code};
use javbot_core::util::nav::{decode_nav, encode_nav};
use javbot_core::util::quiet_hours::in_quiet_hours;
use javbot_core::util::timefmt;
use serde_json::json;
use tempfile::TempDir;

#[test]
fn av_code_matches_python_examples() {
    assert_eq!(
        extract_av_code(Some("SSIS-123")).as_deref(),
        Some("SSIS-123")
    );
    assert_eq!(
        extract_av_code(Some("ssis_123 1080p")).as_deref(),
        Some("SSIS-123")
    );
    assert_eq!(
        extract_av_code(Some("FC2 PPV 1234567")).as_deref(),
        Some("FC2-PPV-1234567")
    );
    assert_eq!(extract_av_code(Some("abc 123")).as_deref(), Some("ABC-123"));
    assert_eq!(extract_av_code(Some("hello world")), None);
    assert_eq!(
        extract_av_code(Some("123456_789")).as_deref(),
        Some("123456_789")
    );
}

#[test]
fn magnet_filter_parsing_and_apply() {
    let filters = MagnetFilters::from_text(Some("SSIS-123 1080p 中文字幕 mkv"));
    assert_eq!(filters.label(), "1080p, 中字, mkv");
    let items = vec![
        MagnetLink {
            title: "SSIS-123 1080p".into(),
            magnet: "magnet:?xt=urn:btih:aaa".into(),
            size: "1 GB".into(),
            source: "javbus".into(),
            tags: vec!["HD".into()],
            seeders: 10,
        },
        MagnetLink {
            title: "SSIS-123 1080p 中字 mkv".into(),
            magnet: "magnet:?xt=urn:btih:bbb".into(),
            size: "2 GB".into(),
            source: "sukebei".into(),
            tags: vec!["中字".into()],
            seeders: 5,
        },
    ];
    let filtered = filters.apply(&items);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].seeders, 5);
}

#[test]
fn navigation_roundtrip_and_validation() {
    let data = encode_nav("favlist", &[("page", "2"), ("sort", "date")]);
    assert!(data.starts_with("nav:page:favlist:page:2:"));
    let (page, params) = decode_nav(&data).unwrap();
    assert_eq!(page, "favlist");
    assert_eq!(params.get("page").map(String::as_str), Some("2"));
    assert!(decode_nav("nav:page:unknown").is_none());
    assert!(decode_nav("nav:page:menu:bad").is_none());
}

#[test]
fn timefmt_preserves_date_only_and_converts_utc() {
    timefmt::configure(Some("Asia/Tokyo"));
    assert_eq!(timefmt::fmt_date(Some("2024-01-02")), "2024-01-02");
    assert_eq!(
        timefmt::fmt_datetime(Some("2024-01-02 23:30:00")),
        "2024-01-03 08:30"
    );
    assert_eq!(
        timefmt::fmt_datetime(Some("2024-01-02T23:30:00Z")),
        "2024-01-03 08:30"
    );
    timefmt::reset();
}

#[test]
fn quiet_hours_wraps_and_equal_disables() {
    let dt = Utc.with_ymd_and_hms(2024, 1, 2, 15, 0, 0).unwrap(); // 00:00 JST
    assert!(in_quiet_hours(Some(dt), 23, 8));
    assert!(!in_quiet_hours(Some(dt), 8, 8));
    assert!(!in_quiet_hours(Some(dt), 8, 23));
}

#[test]
fn ttl_cache_ttl_pin_and_persistence() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("cache.json");
    let cache = TtlCache::new(64, 30, Some(path.clone()), Some(json!("pinned")));
    cache.set(&"a", json!("v"), Some(30), true);
    assert_eq!(cache.get(&"a"), Some(json!("v")));
    let stats = cache.stats();
    assert_eq!(stats.size, 1);
    assert_eq!(stats.hits, 1);
    cache.set(&"pinned", json!(1), None, true);
    assert!(cache.save(true));
    let loaded = TtlCache::new(64, 30, Some(path), Some(json!("pinned")));
    assert_eq!(loaded.get(&"a"), Some(json!("v")));
    assert_eq!(loaded.get(&"pinned"), Some(json!(1)));
    assert_eq!(loaded.cleanup(), 0);
}

#[test]
fn callback_sign_verify_consume_and_persistence() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("callbacks.json");
    let store = CallbackStore::new(604800, path.clone()).unwrap();
    let token = store.act_callback_data("works", "SSIS-123|0");
    assert!(token.starts_with("act:works:"));
    let inner = token.strip_prefix("act:").unwrap();
    let prefix = inner.split(':').next().unwrap();
    assert_eq!(
        store.resolve_callback(prefix, inner, true).as_deref(),
        Some("SSIS-123|0")
    );
    assert_eq!(store.resolve_callback(prefix, inner, true), None);
    // tampering does not consume genuine entry
    let token2 = store.short_callback("search", "abc");
    let parts: Vec<&str> = token2.split(':').collect();
    let bad = format!("search:{}:0000000000000000:{}", parts[1], parts[3]);
    assert_eq!(store.resolve_callback("search", &bad, true), None);
    assert_eq!(
        store.resolve_callback("search", &token2, false).as_deref(),
        Some("abc")
    );
    store.flush();
    let loaded = CallbackStore::new(604800, path).unwrap();
    assert_eq!(
        loaded.resolve_callback("search", &token2, true).as_deref(),
        Some("abc")
    );
}

#[tokio::test]
async fn favorites_crud_pagination_and_push_settings() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("javbot.db");
    let mgr = FavoritesManager::create(path).await.unwrap();
    assert!(mgr.sync_user(1, Some("u"), Some("f"), None).await);
    assert!(
        mgr.add_favorite(
            1,
            "三上悠亚",
            Some("id1"),
            Some(&json!({"extra_info": {"cup": "E"}}))
        )
        .await
    );
    assert!(mgr.is_favorite(1, "三上悠亚").await);
    assert!(!mgr.is_favorite(1, "三上悠亞").await); // NOCASE only ASCII folding
    let page = mgr.get_favorites(1, 10, None).await;
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].actress_name, "三上悠亚");
    assert!(mgr.record_favorite_query(1, "三上悠亚").await);
    assert!(!mgr.record_favorite_query(1, "三上悠亚").await);
    let recent = mgr.get_recent_favorite_queries(1, 10).await;
    assert_eq!(recent.len(), 1);
    assert!(mgr.set_push_mode(1, "digest").await);
    let settings = mgr.get_push_settings(1).await;
    assert!(settings.push_enabled);
    assert_eq!(settings.push_mode, "digest");
    assert!(mgr.set_user_language(1, "ja_JP").await);
    assert_eq!(mgr.get_user_language(1).await, "ja_JP");
    assert_eq!(mgr.peek_user_language(1).await.as_deref(), Some("ja_JP"));
    assert!(mgr.remove_favorite(1, "三上悠亚").await);
    assert!(mgr.get_favorites(1, 10, None).await.items.is_empty());
}

#[tokio::test]
async fn push_outbox_enqueue_claim_confirm() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("javbot.db");
    let mgr = FavoritesManager::create(path).await.unwrap();
    mgr.sync_user(7, None, None, None).await;
    mgr.add_favorite(7, "Actress", None, None).await;
    let work = javbot_core::models::MergedWork {
        id: "SSIS-123".into(),
        title: "T".into(),
        date: "2024-01-01".into(),
        ..Default::default()
    };
    assert!(
        mgr.enqueue_push_work(7, "SSIS-123", "favorite", "Actress", "instant", Some(&work))
            .await
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    let deliveries = mgr.claim_push_outbox(Some(now), 120.0, None, true).await;
    assert_eq!(deliveries.len(), 1);
    assert_eq!(deliveries[0].av_id, "SSIS-123");
    assert!(mgr.are_push_deliveries_current(&deliveries).await);
    assert!(
        mgr.confirm_push_delivery(&deliveries, Some(now + 1.0))
            .await
    );
    assert!(mgr.is_work_seen(7, "SSIS-123").await);
    assert!(
        mgr.claim_push_outbox(Some(now + 2.0), 120.0, None, true)
            .await
            .is_empty()
    );
}

#[test]
fn config_from_env_defaults_and_validation() {
    // Use isolated process env guard: this test may race with other env tests; only checks parse helpers.
    let _ = BotConfig::from_env(); // just ensure no panic
    assert!(javbot_core::config::env_bool(
        "__JAVBOT_TEST_NONEXISTENT__",
        "1"
    ));
    assert!(!javbot_core::config::env_bool(
        "__JAVBOT_TEST_NONEXISTENT__",
        "0"
    ));
}
#[test]
fn i18n_translates_and_falls_back() {
    use javbot_core::services::i18n::{I18nService, detect_language};
    let i18n = I18nService::new("zh_CN");
    assert!(i18n.t("bot_welcome", "en_US").contains("Welcome"));
    assert!(i18n.t("bot_welcome", "ja_JP").contains("おかえりなさい"));
    assert!(i18n.t("bot_welcome", "ja_JP").contains("<br>"));
    assert!(!i18n.t("bot_welcome", "ja_JP").contains("JavBot"));
    assert!(!i18n.t("bot_welcome", "ja_JP").contains("<b>"));
    assert!(i18n.t("bot_welcome", "zh_CN").contains("欢迎"));
    assert!(i18n.t("bot_welcome", "fr_FR").contains("欢迎"));
    assert_eq!(i18n.t("__missing_key__", "en_US"), "__missing_key__");
    let formatted = i18n.tf("fav_exported", "en_US", &["3"]);
    assert!(formatted.contains('3'), "formatted={formatted}");
    assert!(!formatted.contains("{}"), "formatted={formatted}");
    assert_eq!(detect_language(Some("ja-JP"), "zh_CN"), "ja_JP");
    assert_eq!(detect_language(Some("en_GB"), "zh_CN"), "en_US");
    assert_eq!(detect_language(Some("ko-KR"), "zh_CN"), "zh_CN");
}

#[tokio::test]
async fn series_subscriptions_are_scoped_listed_and_removable_per_user() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("javbot.db");
    let mgr = FavoritesManager::create(path).await.unwrap();
    mgr.sync_user(1, None, None, None).await;
    mgr.sync_user(2, None, None, None).await;
    assert!(mgr.subscribe_series(1, "S2", "Series Two").await);
    assert!(mgr.subscribe_series(1, "S1", "Series One").await);
    assert!(mgr.subscribe_series(2, "S1", "Series One").await);

    let user1 = mgr.get_series_subscriptions(1).await;
    assert_eq!(user1.len(), 2);
    assert_eq!(user1[0].series_id, "S1");
    assert_eq!(user1[1].series_id, "S2");
    assert_eq!(mgr.get_series_subscriptions(2).await.len(), 1);

    assert!(mgr.unsubscribe_series(1, "S1").await);
    let user1 = mgr.get_series_subscriptions(1).await;
    assert_eq!(user1.len(), 1);
    assert_eq!(user1[0].series_id, "S2");
    assert!(mgr.is_series_subscribed(2, "S1").await);
}

#[test]
fn series_push_mode_respects_settings() {
    let digest = PushSettings {
        push_enabled: true,
        push_mode: "digest".to_string(),
        last_check: None,
    };
    assert_eq!(
        javbot_core::handlers::push::series_push_mode(&digest).as_deref(),
        Some("digest")
    );
    let instant = PushSettings {
        push_enabled: true,
        push_mode: String::new(),
        last_check: None,
    };
    assert_eq!(
        javbot_core::handlers::push::series_push_mode(&instant).as_deref(),
        Some("instant")
    );
    let off = PushSettings {
        push_enabled: false,
        push_mode: "instant".to_string(),
        last_check: None,
    };
    assert_eq!(javbot_core::handlers::push::series_push_mode(&off), None);
    let mode_off = PushSettings {
        push_enabled: true,
        push_mode: "off".to_string(),
        last_check: None,
    };
    assert_eq!(
        javbot_core::handlers::push::series_push_mode(&mode_off),
        None
    );
}
