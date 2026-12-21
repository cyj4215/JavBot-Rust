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
    let _ = state
        .telegram
        .set_my_commands(&commands_for("zh_CN"), None)
        .await;
    if let Err(e) = state.telegram.set_chat_menu_button().await {
        tracing::warn!("设置菜单按钮失败: {e}");
    }
    if let Some(admin_id) = state.config.admin_user_id {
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
    let filter = parse_log_filter(level);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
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
            crate::handlers::common::dispatch_update(state, update).await;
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
        crate::handlers::common::dispatch_update(state, update).await;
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
