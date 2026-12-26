use crate::activity::ActivityManager;
use crate::callback::CallbackStore;
use crate::config::BotConfig;
use crate::db::{FavoritesManager, SearchCacheManager};
use crate::image_cache::CoverCache;
use crate::services::service::ActressService;
use crate::telegram::TelegramClient;
use crate::util::timefmt;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::task::JoinHandle;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<BotConfig>,
    pub service: Arc<ActressService>,
    pub favorites: Arc<FavoritesManager>,
    pub search_cache: Arc<SearchCacheManager>,
    pub callback: Arc<CallbackStore>,
    pub telegram: TelegramClient,
    pub activity: Arc<ActivityManager>,
    pub cover_cache: Arc<CoverCache>,
    pub start_time: Instant,
    pub start_unix: f64,
}

impl AppState {
    pub async fn build(config: BotConfig) -> Result<Arc<Self>, String> {
        let sqlite_path = config.sqlite_path.clone();
        let favorites = Arc::new(
            FavoritesManager::create(sqlite_path.clone())
                .await
                .map_err(|e| format!("初始化 SQLite 失败: {e}"))?,
        );
        let search_cache = Arc::new(
            SearchCacheManager::create(sqlite_path)
                .await
                .map_err(|e| format!("初始化搜索缓存失败: {e}"))?,
        );
        let service = ActressService::new(&config)?;
        let callback = Arc::new(CallbackStore::default_store()?);
        let telegram = TelegramClient::new(&config.token, &config.proxy_addr)?;
        let cover_cache = Arc::new(CoverCache::from_env());
        let start_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        Ok(Arc::new(Self {
            config: Arc::new(config),
            service,
            favorites,
            search_cache,
            callback,
            telegram,
            activity: Arc::new(ActivityManager::new()),
            cover_cache,
            start_time: Instant::now(),
            start_unix,
        }))
    }

    /// Lightweight `AppState` for unit tests, backed by a local Telegram mock
    /// host that is never contacted unless a test triggers a send.
    #[cfg(test)]
    pub(crate) async fn new_for_test(config: BotConfig) -> Result<Arc<Self>, String> {
        let sqlite_path = config.sqlite_path.clone();
        let favorites = Arc::new(
            FavoritesManager::create(sqlite_path.clone())
                .await
                .map_err(|e| format!("初始化 SQLite 失败: {e}"))?,
        );
        let search_cache = Arc::new(
            SearchCacheManager::create(sqlite_path)
                .await
                .map_err(|e| format!("初始化搜索缓存失败: {e}"))?,
        );
        let service = ActressService::new(&config)?;
        let callback = Arc::new(CallbackStore::default_store()?);
        let telegram = TelegramClient::new("test-token", "")?.with_base_url("http://127.0.0.1:1");
        let cover_cache = Arc::new(CoverCache::new(
            std::env::temp_dir().join("javbot-test-covers"),
            1_000_000,
            10,
        ));
        Ok(Arc::new(Self {
            config: Arc::new(config),
            service,
            favorites,
            search_cache,
            callback,
            telegram,
            activity: Arc::new(ActivityManager::new()),
            cover_cache,
            start_time: Instant::now(),
            start_unix: 0.0,
        }))
    }

    pub async fn flush_persistent_state(&self) {
        self.callback.flush();
        self.service.flush_caches();
    }
}
pub const APP_VERSION: &str = "1.1.0";

async fn setup_startup(state: &Arc<AppState>) -> Result<(), String> {
    timefmt::configure(Some(state.config.display_tz.as_str()));
    state.service.start_rank_background_refresh();
    use crate::handlers::common::commands_for;
    for (locale, code) in [("zh_CN", "zh"), ("en_US", "en"), ("ja_JP", "ja")] {
        if let Err(e) = state
            .telegram
            .set_my_commands(&commands_for(locale), Some(code))
            .await
        {
            tracing::warn!("设置命令菜单失败 ({locale}): {e}");
        }
    }
    for (locale, code) in [("zh_CN", "zh"), ("en_US", "en"), ("ja_JP", "ja")] {
        let short = state.service.i18n.t("bot_short_description", locale);
        if let Err(e) = state
            .telegram
            .set_my_short_description(&short, Some(code))
            .await
        {
            tracing::warn!("设置机器人短描述失败 ({locale}): {e}");
        }
        let description = state.service.i18n.t("bot_description", locale);
        if let Err(e) = state
            .telegram
            .set_my_description(&description, Some(code))
            .await
        {
            tracing::warn!("设置机器人描述失败 ({locale}): {e}");
        }
    }
    let _ = state
        .telegram
        .set_my_commands(&commands_for("zh_CN"), None)
        .await;
    // Default (no language_code) descriptions use the configured default locale,
    // matching the default `setMyCommands` fallback above.
    let default_lang = state.service.i18n.default_lang().to_string();
    let short_default = state.service.i18n.t("bot_short_description", &default_lang);
    if let Err(e) = state
        .telegram
        .set_my_short_description(&short_default, None)
        .await
    {
        tracing::warn!("设置默认机器人短描述失败 ({default_lang}): {e}");
    }
    let description_default = state.service.i18n.t("bot_description", &default_lang);
    if let Err(e) = state
        .telegram
        .set_my_description(&description_default, None)
        .await
    {
        tracing::warn!("设置默认机器人描述失败 ({default_lang}): {e}");
    }
    if let Err(e) = state.telegram.set_chat_menu_button().await {
        tracing::warn!("设置菜单按钮失败: {e}");
    }
    if let Some(admin_id) = state.config.admin_user_id {
        let telegram = state.telegram.clone();
        let sender: crate::health::AlertSender = Arc::new(move |text: String| {
            let telegram = telegram.clone();
            match tokio::runtime::Handle::try_current() {
                Ok(handle) => {
                    handle.spawn(async move {
                        if let Err(err) = telegram
                            .send_message(admin_id, &text, None, None, true)
                            .await
                        {
                            tracing::warn!("发送错误告警失败: {err}");
                        }
                    });
                }
                Err(_) => tracing::warn!("无 tokio 运行时，跳过错误告警发送"),
            }
        });
        crate::health::set_alert_sender(Some(sender));
        let text = crate::handlers::common::startup_message_text(
            &state.service.i18n,
            APP_VERSION,
            crate::services::i18n::LANG_ZH,
        );
        match state
            .telegram
            .send_message(admin_id, &text, Some("HTML"), None, true)
            .await
        {
            Ok(_) => tracing::info!("启动消息发送成功"),
            Err(e) => tracing::error!("发送启动消息失败: {e}"),
        }
    } else {
        crate::health::set_alert_sender(None);
        tracing::warn!("ADMIN_USER_ID 未设置，跳过启动消息");
    }
    Ok(())
}

fn interval_secs(value: i64) -> u64 {
    value.max(1) as u64
}

fn spawn_interval<F, Fut>(name: &'static str, interval: u64, first: u64, task: F) -> JoinHandle<()>
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(first)).await;
        loop {
            task().await;
            let _ = name;
            tokio::time::sleep(Duration::from_secs(interval)).await;
        }
    })
}

fn parse_log_filter(level: &str) -> tracing_subscriber::EnvFilter {
    tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        let directive = match level.to_uppercase().as_str() {
            "DEBUG" => "debug",
            "WARNING" | "WARN" => "warn",
            "ERROR" => "error",
            _ => "info",
        };
        tracing_subscriber::EnvFilter::new(directive)
    })
}

pub fn init_logging(level: &str) {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let filter = parse_log_filter(level);
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(true))
        .with(crate::health::ErrorRingLayer)
        .try_init();
}

struct UserLocks {
    locks: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
}

impl UserLocks {
    fn new() -> Self {
        Self {
            locks: Mutex::new(HashMap::new()),
        }
    }

    fn get(&self, user_id: i64) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.locks.lock();
        if !map.contains_key(&user_id) {
            if map.len() >= 4096
                && let Some(first) = map.keys().next().copied()
            {
                map.remove(&first);
            }
            map.insert(user_id, Arc::new(tokio::sync::Mutex::new(())));
        }
        map.get(&user_id).cloned().unwrap()
    }
}

fn describe_update(update: &crate::telegram::Update) -> String {
    if let Some(query) = update.callback_query.as_ref() {
        return crate::util::perf::describe_callback(query.data.as_deref());
    }
    let text = update
        .message
        .as_ref()
        .and_then(|message| message.text.as_deref());
    crate::util::perf::describe_message(text)
}

async fn dispatch_with_perf(state: Arc<AppState>, update: crate::telegram::Update, user_id: i64) {
    let action = describe_update(&update);
    let _ = crate::util::perf::trace_update(&action, Some(user_id), || {
        crate::handlers::common::dispatch_update(state, update)
    })
    .await;
}

async fn process_update_with_lock(
    state: Arc<AppState>,
    update: crate::telegram::Update,
    locks: Arc<UserLocks>,
) {
    let is_cancel = update
        .callback_query
        .as_ref()
        .and_then(|q| q.data.as_deref())
        .map(|d| d.starts_with("cancel:"))
        .unwrap_or(false);
    let user_id = update.effective_user().map(|u| u.id);
    if is_cancel || user_id.is_none() {
        crate::handlers::common::dispatch_update(state, update).await;
        return;
    }
    let user_id = user_id.unwrap();
    let lock = locks.get(user_id);
    if update.callback_query.is_some() {
        if let Ok(guard) = lock.try_lock() {
            dispatch_with_perf(state, update, user_id).await;
            drop(guard);
        } else if let Some(q) = update.callback_query.as_ref() {
            let lang = crate::handlers::common::lang_for_update(&state, &update).await;
            let text = state.service.i18n.t("action_loading", &lang);
            let _ = state
                .telegram
                .answer_callback_query(&q.id, Some(&text), false)
                .await;
        }
    } else {
        let _guard = lock.lock().await;
        dispatch_with_perf(state, update, user_id).await;
    }
}

pub async fn setup_background_jobs(state: &Arc<AppState>) -> Vec<JoinHandle<()>> {
    let mut tasks = Vec::new();
    {
        tasks.push(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(10)).await;
            loop {
                crate::healthcheck::write_heartbeat(None);
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        }));
    }
    {
        let st = state.clone();
        tasks.push(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            loop {
                st.flush_persistent_state().await;
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        }));
    }
    if state.config.push_enabled_global {
        let config = state.config.clone();
        {
            let st = state.clone();
            tasks.push(spawn_interval(
                "push_new_works",
                interval_secs(config.push_check_interval),
                10,
                move || {
                    let st = st.clone();
                    async move { crate::handlers::push::check_and_push_new_works(&st).await }
                },
            ));
        }
        {
            let st = state.clone();
            tasks.push(spawn_interval(
                "push_series",
                interval_secs(config.push_check_interval),
                20,
                move || {
                    let st = st.clone();
                    async move { crate::handlers::push::check_and_push_series_works(&st).await }
                },
            ));
        }
        {
            let st = state.clone();
            tasks.push(spawn_interval(
                "push_pending_magnets",
                interval_secs(config.push_magnet_check_interval),
                60,
                move || {
                    let st = st.clone();
                    async move { crate::handlers::push::check_pending_push_magnets(&st).await }
                },
            ));
        }
        {
            let st = state.clone();
            tasks.push(spawn_interval("push_outbox", 30, 30, move || {
                let st = st.clone();
                async move { crate::handlers::push::dispatch_push_outbox(&st).await }
            }));
        }
        {
            let st = state.clone();
            tasks.push(spawn_interval("report", 3600, 3600, move || {
                let st = st.clone();
                async move { crate::handlers::report::check_and_send_report(&st).await }
            }));
        }
        {
            let st = state.clone();
            tasks.push(spawn_interval(
                "digest",
                interval_secs(config.push_digest_interval),
                interval_secs(config.push_digest_interval),
                move || {
                    let st = st.clone();
                    async move { crate::handlers::push::check_and_send_digests(&st).await }
                },
            ));
        }
        {
            let st = state.clone();
            tasks.push(tokio::spawn(async move {
                loop {
                    let now = chrono::Utc::now();
                    let today3 = now.date_naive().and_hms_opt(3, 0, 0).unwrap();
                    let target = if now.naive_utc() < today3 {
                        today3.and_utc()
                    } else {
                        (today3 + chrono::Duration::days(1)).and_utc()
                    };
                    let wait = (target - now).to_std().unwrap_or(Duration::from_secs(60));
                    tokio::time::sleep(wait).await;
                    if let Ok(favs) =
                        crate::db::FavoritesManager::create(st.config.sqlite_path.clone()).await
                    {
                        let _ = favs.cleanup_old_data(90).await;
                        favs.optimize_database().await;
                    }
                    if let Ok(sc) =
                        crate::db::SearchCacheManager::create(st.config.sqlite_path.clone()).await
                    {
                        let _ = sc.cleanup_expired().await;
                    }
                }
            }));
        }
    }
    tasks
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = async {
                if let Some(sig) = term.as_mut() {
                    sig.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

pub async fn run_bot(config: BotConfig) -> Result<(), String> {
    timefmt::configure(Some(config.display_tz.as_str()));
    let state = AppState::build(config).await?;
    setup_startup(&state).await?;
    let jobs = setup_background_jobs(&state).await;
    let locks = Arc::new(UserLocks::new());
    let mut offset: Option<i64> = None;
    let result: Result<(), String> = loop {
        tokio::select! {
            _ = shutdown_signal() => {
                tracing::info!("收到退出信号，正在关闭");
                break Ok(());
            }
            res = state.telegram.get_updates(offset, 30) => {
                match res {
                    Ok(updates) => {
                        for update in updates {
                            offset = Some(update.update_id + 1);
                            let st = state.clone();
                            let lk = locks.clone();
                            tokio::spawn(async move {
                                process_update_with_lock(st, update, lk).await;
                            });
                        }
                    }
                    Err(e) => {
                        tracing::warn!("getUpdates 失败: {e}");
                        tokio::time::sleep(Duration::from_secs(3)).await;
                    }
                }
            }
        }
    };
    for job in jobs {
        job.abort();
    }
    state.service.stop_rank_background_refresh();
    state.flush_persistent_state().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{FavoritesManager, SearchCacheManager};
    use crate::image_cache::CoverCache;
    use crate::telegram::TelegramClient;
    use std::collections::HashSet;
    use std::sync::Mutex as StdMutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[derive(Clone, Debug)]
    struct Call {
        method: String,
        body: serde_json::Value,
    }

    async fn spawn_mock() -> (
        String,
        Arc<StdMutex<Vec<Call>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let calls = Arc::new(StdMutex::new(Vec::new()));
        let calls_bg = calls.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let calls = calls_bg.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let header_end;
                    loop {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let len = headers
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            if k.eq_ignore_ascii_case("content-length") {
                                v.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    while buf.len() < header_end + len {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let raw =
                        String::from_utf8_lossy(&buf[header_end..header_end + len]).to_string();
                    let body = serde_json::from_str::<serde_json::Value>(&raw)
                        .unwrap_or(serde_json::Value::Null);
                    let first = headers.lines().next().unwrap_or("");
                    let path = first.split_whitespace().nth(1).unwrap_or("");
                    let method = path.rsplit('/').next().unwrap_or("").to_string();
                    calls.lock().unwrap().push(Call {
                        method: method.clone(),
                        body,
                    });
                    let response = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 26\r\nConnection: close\r\n\r\n{\"ok\":true,\"result\":true}";
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), calls, task)
    }

    #[tokio::test]
    async fn setup_startup_sets_localized_bot_descriptions_by_language() {
        let dir = tempfile::tempdir().unwrap();
        let (base_url, calls, task) = spawn_mock().await;
        let _ = &task;
        let config = BotConfig {
            token: "test-token".to_string(),
            proxy_addr: String::new(),
            sqlite_path: dir.path().join("bot.db").to_string_lossy().into_owned(),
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
        };
        let favorites = Arc::new(FavoritesManager::create(&config.sqlite_path).await.unwrap());
        let search_cache = Arc::new(
            SearchCacheManager::create(&config.sqlite_path)
                .await
                .unwrap(),
        );
        let service = ActressService::new(&config).unwrap();
        let callback = Arc::new(CallbackStore::default_store().unwrap());
        let telegram = TelegramClient::new(&config.token, "")
            .unwrap()
            .with_base_url(base_url);
        let state = Arc::new(AppState {
            config: Arc::new(config),
            service,
            favorites,
            search_cache,
            callback,
            telegram,
            activity: Arc::new(ActivityManager::new()),
            cover_cache: Arc::new(CoverCache::new(dir.path().join("covers"), 1_000_000, 10)),
            start_time: Instant::now(),
            start_unix: 0.0,
        });
        setup_startup(&state).await.unwrap();
        let calls = calls.lock().unwrap().clone();
        for (locale, code) in [("zh_CN", "zh"), ("en_US", "en"), ("ja_JP", "ja")] {
            let short = state.service.i18n.t("bot_short_description", locale);
            let desc = state.service.i18n.t("bot_description", locale);
            let short_call = calls
                .iter()
                .find(|c| c.method == "setMyShortDescription" && c.body["language_code"] == code)
                .unwrap_or_else(|| panic!("missing setMyShortDescription for {code}"));
            assert_eq!(
                short_call.body["short_description"], short,
                "wrong short description for {code}"
            );
            assert!(short_call.body.get("description").is_none());
            let desc_call = calls
                .iter()
                .find(|c| c.method == "setMyDescription" && c.body["language_code"] == code)
                .unwrap_or_else(|| panic!("missing setMyDescription for {code}"));
            assert_eq!(
                desc_call.body["description"], desc,
                "wrong description for {code}"
            );
        }
        // After the localized loop, default (no language_code) descriptions are set
        // from the configured default locale, like the default setMyCommands.
        let localized_call = |method: &str, code: &str| {
            calls
                .iter()
                .position(|c| c.method == method && c.body["language_code"] == code)
                .unwrap_or_else(|| panic!("missing {method} for {code}"))
        };
        let default_call = |method: &str| {
            calls
                .iter()
                .position(|c| c.method == method && c.body.get("language_code").is_none())
                .unwrap_or_else(|| panic!("missing default {method}: {calls:?}"))
        };
        let last_localized = [
            localized_call("setMyShortDescription", "zh"),
            localized_call("setMyShortDescription", "en"),
            localized_call("setMyShortDescription", "ja"),
            localized_call("setMyDescription", "zh"),
            localized_call("setMyDescription", "en"),
            localized_call("setMyDescription", "ja"),
        ]
        .into_iter()
        .max()
        .unwrap();
        let default_short_idx = default_call("setMyShortDescription");
        let default_desc_idx = default_call("setMyDescription");
        assert!(
            default_short_idx > last_localized && default_desc_idx > last_localized,
            "default description calls must come after the localized loop:              short={default_short_idx} desc={default_desc_idx} last_localized={last_localized}"
        );
        let default_lang = state.service.i18n.default_lang().to_string();
        let default_short_call = calls
            .iter()
            .find(|c| c.method == "setMyShortDescription" && c.body.get("language_code").is_none())
            .expect("default setMyShortDescription");
        assert_eq!(
            default_short_call.body["short_description"],
            state.service.i18n.t("bot_short_description", &default_lang),
            "default short description must use default_lang {default_lang}"
        );
        assert!(default_short_call.body.get("description").is_none());
        let default_desc_call = calls
            .iter()
            .find(|c| c.method == "setMyDescription" && c.body.get("language_code").is_none())
            .expect("default setMyDescription");
        assert_eq!(
            default_desc_call.body["description"],
            state.service.i18n.t("bot_description", &default_lang),
            "default description must use default_lang {default_lang}"
        );
        assert!(default_desc_call.body.get("short_description").is_none());
        // The three localizations must actually differ, proving locale lookup did not fall back.
        let english = state.service.i18n.t("bot_description", "en_US");
        let chinese = state.service.i18n.t("bot_description", "zh_CN");
        let japanese = state.service.i18n.t("bot_description", "ja_JP");
        assert_ne!(english, chinese);
        assert_ne!(japanese, chinese);
        assert_ne!(english, japanese);
    }
}
