use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::push::{DigestItem, format_digest, format_push_notification};
use crate::formatters::ui::{join_blocks, nl2br_paras, rich_title};
use crate::handlers::common::{
    edit_html_or_send, is_allowed, lang_for_update, make_translator, settings_view, t, tf,
};
use crate::models::{MergedWork, PUSH_LEASE_SECONDS, PushDelivery};
use crate::navigation::encode_nav;
use crate::telegram::{
    CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, Message, PhotoInput, TelegramError,
    Update,
};
use crate::util::quiet_hours::quiet_now;
use crate::util::timefmt::now_str;
use futures_util::stream::{self, StreamExt};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

const MAX_CONCURRENT_QUERIES: usize = 5;
const PUSH_BATCH_SIZE: usize = 5;
const PUSH_MODES: [&str; 3] = ["instant", "digest", "off"];

fn effective_push_mode(settings: &crate::db::favorites::PushSettings) -> String {
    if settings.push_mode.is_empty() {
        "instant".to_string()
    } else {
        settings.push_mode.clone()
    }
}

/// Series subscriptions are pushed in both instant and digest mode, unless
/// the user disabled push or selected the off mode.
pub fn series_push_mode(settings: &crate::db::favorites::PushSettings) -> Option<String> {
    if !settings.push_enabled {
        return None;
    }
    let mode = effective_push_mode(settings);
    if mode == "off" { None } else { Some(mode) }
}

#[derive(Debug)]
enum PushSendError {
    Telegram(TelegramError),
    NoLongerCurrent,
    Other(String),
}

impl From<TelegramError> for PushSendError {
    fn from(err: TelegramError) -> Self {
        Self::Telegram(err)
    }
}

impl std::fmt::Display for PushSendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PushSendError::Telegram(err) => write!(f, "{err}"),
            PushSendError::NoLongerCurrent => write!(f, "delivery is no longer current"),
            PushSendError::Other(message) => write!(f, "{message}"),
        }
    }
}

struct DeliveryGuard<'a> {
    state: &'a Arc<AppState>,
    deliveries: &'a [PushDelivery],
    first: &'a PushDelivery,
}

impl DeliveryGuard<'_> {
    async fn check(&self) -> Result<(), PushSendError> {
        let config = &self.state.config;
        let allowed = config.allowed_user_ids.is_empty()
            || config.allowed_user_ids.contains(&self.first.user_id);
        let mode_enabled = self.first.mode == "instant" || config.push_digest_enabled;
        if !(config.push_enabled_global
            && allowed
            && mode_enabled
            && self
                .state
                .favorites
                .are_push_deliveries_current(self.deliveries)
                .await)
        {
            return Err(PushSendError::NoLongerCurrent);
        }
        Ok(())
    }
}

async fn guard_check(guard: Option<&DeliveryGuard<'_>>) -> Result<(), PushSendError> {
    if let Some(guard) = guard {
        guard.check().await?;
    }
    Ok(())
}

async fn deny_command_push(state: &Arc<AppState>, update: &Update, msg: &Message) -> bool {
    if is_allowed(update, &state.config.allowed_user_ids) {
        return true;
    }
    let lang = state.service.i18n.default_lang();
    let text = t(state, lang, "no_permission");
    let _ = state
        .telegram
        .send_message(msg.chat.id, &text, Some("HTML"), None, true)
        .await;
    false
}

async fn deny_callback_push(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) -> bool {
    if is_allowed(update, &state.config.allowed_user_ids) {
        return true;
    }
    let lang = lang_for_update(state, update).await;
    let text = t(state, &lang, "no_permission_alert");
    let _ = state
        .telegram
        .answer_callback_query(&q.id, Some(&text), true)
        .await;
    false
}

fn push_action_keyboard(state: &Arc<AppState>, lang: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![vec![
        InlineKeyboardButton::callback(
            t(state, lang, "menu_settings"),
            encode_nav("settings", &[]),
        ),
        InlineKeyboardButton::callback(t(state, lang, "nav_menu"), encode_nav("menu", &[])),
    ]])
}

pub async fn push_toggle_cmd(
    state: &Arc<AppState>,
    update: &Update,
    msg: &Message,
    args: &[String],
) {
    if !deny_command_push(state, update, msg).await {
        return;
    }
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;

    if args.is_empty() {
        let (text, keyboard) = settings_view(state, user.id, &lang).await;
        if let Err(err) = state
            .activity
            .send_replace(
                &state.telegram,
                msg,
                user.id,
                SessionForm::Rich,
                &text,
                None,
                Some(&keyboard),
            )
            .await
        {
            tracing::error!("发送推送设置失败: {err}");
        }
        return;
    }

    let action = args[0].to_lowercase();
    let (reply_key, mode) = match action.as_str() {
        "on" | "enable" | "开启" => ("push_enabled_msg", "instant"),
        "digest" | "汇总" => ("push_digest_enabled_msg", "digest"),
        "off" | "disable" | "关闭" => ("push_disabled_msg", "off"),
        _ => ("", ""),
    };
    if mode.is_empty() {
        let text = join_blocks(&[
            rich_title(&t(state, &lang, "tag_push")),
            nl2br_paras(&t(state, &lang, "push_usage")),
        ]);
        let keyboard = push_action_keyboard(state, &lang);
        let _ = state
            .activity
            .send_replace(
                &state.telegram,
                msg,
                user.id,
                SessionForm::Rich,
                &text,
                None,
                Some(&keyboard),
            )
            .await;
        return;
    }
    let _ = state.favorites.set_push_mode(user.id, mode).await;
    let text = join_blocks(&[
        rich_title(&t(state, &lang, "tag_push")),
        nl2br_paras(&t(state, &lang, reply_key)),
    ]);
    let keyboard = push_action_keyboard(state, &lang);
    let _ = state
        .activity
        .send_replace(
            &state.telegram,
            msg,
            user.id,
            SessionForm::Rich,
            &text,
            None,
            Some(&keyboard),
        )
        .await;
}

pub async fn push_mode_callback(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) {
    if !deny_callback_push(state, update, q).await {
        return;
    }
    let data = q.data.as_deref().unwrap_or("");
    if !data.starts_with("pushmode:") {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    }
    let mode = &data["pushmode:".len()..];
    if !PUSH_MODES.contains(&mode) {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    }
    let lang = lang_for_update(state, update).await;
    let mode_key = match mode {
        "instant" => "push_mode_instant_btn",
        "digest" => "push_mode_digest_btn",
        _ => "push_mode_off_btn",
    };
    let mode_label = t(state, &lang, mode_key);
    let toast = tf(state, &lang, "push_mode_set", &[&mode_label]);
    let user_id = update
        .effective_user()
        .map(|user| user.id)
        .unwrap_or(q.from.id);
    if user_id == 0 {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    }
    let _ = state.favorites.set_push_mode(user_id, mode).await;
    let _ = state
        .telegram
        .answer_callback_query(&q.id, Some(&toast), false)
        .await;
    if let Some(msg) = q.message.as_ref() {
        let (text, keyboard) = settings_view(state, user_id, &lang).await;
        edit_html_or_send(state, msg.chat.id, msg.message_id, &text, Some(&keyboard)).await;
    }
}

async fn check_user_new_works(state: &Arc<AppState>, user_id: i64) -> usize {
    let config = &state.config;
    if !config.allowed_user_ids.is_empty() && !config.allowed_user_ids.contains(&user_id) {
        return 0;
    }
    let settings = state.favorites.get_push_settings(user_id).await;
    let mode = effective_push_mode(&settings);
    if mode == "off" || !settings.push_enabled {
        return 0;
    }
    let favorites = state
        .favorites
        .get_favorites(user_id, 100, None)
        .await
        .items;
    let mut discovered = 0usize;

    for fav in favorites {
        let actress_name = fav.actress_name;
        if actress_name.trim().is_empty() {
            continue;
        }
        let profile = state.service.query_profile_async(&actress_name).await;
        if !profile.found {
            continue;
        }
        let Some(latest) = profile.latest_works else {
            continue;
        };
        if latest.is_empty() {
            continue;
        }
        let latest_ids: HashSet<String> = latest
            .iter()
            .filter(|work| !work.id.is_empty())
            .map(|work| work.id.clone())
            .collect();
        for work in latest {
            let av_id = work.id.clone();
            if av_id.is_empty() {
                continue;
            }
            if state.favorites.is_work_seen(user_id, &av_id).await {
                continue;
            }
            let meta = state.service.get_av_meta(&av_id).await;
            let magnets: Vec<crate::models::MagnetLink> = meta
                .magnets
                .iter()
                .filter(|magnet| !magnet.magnet.is_empty())
                .cloned()
                .collect();
            if magnets.is_empty() {
                let _ = state
                    .favorites
                    .add_pending_magnet(user_id, &av_id, &actress_name, Some(&work), None)
                    .await;
                continue;
            }
            let mut enriched = work;
            enriched.magnets = magnets;
            if state
                .favorites
                .enqueue_push_work(
                    user_id,
                    &av_id,
                    "favorite",
                    &actress_name,
                    &mode,
                    Some(&enriched),
                )
                .await
            {
                tracing::info!("发现新作品: {actress_name} - {av_id}");
                discovered += 1;
            }
            let _ = state.favorites.delete_pending_magnet(user_id, &av_id).await;
        }
        let _ = state
            .favorites
            .prune_pending_magnets(user_id, &actress_name, &latest_ids)
            .await;
    }
    let _ = state.favorites.update_last_check(user_id).await;
    discovered
}

pub async fn check_and_push_new_works(state: &Arc<AppState>) {
    if !state.config.push_enabled_global {
        tracing::info!("推送功能全局关闭，跳过检查");
        return;
    }
    tracing::info!("开始检查新作品推送");
    let user_ids = state.favorites.get_users_with_push_enabled().await;
    tracing::info!("找到 {} 个开启推送的用户", user_ids.len());
    if user_ids.is_empty() {
        return;
    }

    let total_users = user_ids.len();
    let mut new_works_total = 0usize;
    let mut users_with_new_works = 0usize;

    for (batch_index, batch) in user_ids.chunks(PUSH_BATCH_SIZE).enumerate() {
        let start = batch_index * PUSH_BATCH_SIZE + 1;
        let end = start + batch.len() - 1;
        tracing::info!("处理用户批次 {start}-{end}");
        let results: Vec<usize> = stream::iter(batch.iter().copied().map(|user_id| {
            let state = state.clone();
            async move { check_user_new_works(&state, user_id).await }
        }))
        .buffer_unordered(MAX_CONCURRENT_QUERIES)
        .collect()
        .await;
        for count in results {
            if count > 0 {
                new_works_total += count;
                users_with_new_works += 1;
            }
        }
        if end < total_users {
            let delay = state.config.push_batch_delay.max(0) as u64;
            if delay > 0 {
                tokio::time::sleep(Duration::from_secs(delay)).await;
            }
        }
    }

    tracing::info!("新作品检查完成");
    if let Some(admin_user_id) = state.config.admin_user_id
        && new_works_total > 0
    {
        let summary = format!(
            "推送检查完成\n总用户: {total_users}\n新作品: {new_works_total}\n有更新: {users_with_new_works} 人"
        );
        if let Err(err) = state
            .telegram
            .send_message(admin_user_id, &summary, None, None, true)
            .await
        {
            tracing::error!("发送推送摘要失败: {err}");
        }
    }
}

async fn probe_pending_magnet(
    state: &Arc<AppState>,
    row: crate::db::favorites::PendingMagnet,
) -> usize {
    let user_id = row.user_id;
    let av_id = row.av_id;
    let actress_name = row.actress_name;
    let config = &state.config;
    if !config.allowed_user_ids.is_empty() && !config.allowed_user_ids.contains(&user_id) {
        return 0;
    }
    let settings = state.favorites.get_push_settings(user_id).await;
    let mode = effective_push_mode(&settings);
    if mode == "off" || !settings.push_enabled {
        return 0;
    }
    if !state.favorites.is_favorite(user_id, &actress_name).await {
        let _ = state.favorites.delete_pending_magnet(user_id, &av_id).await;
        return 0;
    }

    let lookup = state.service.get_av_magnets_async(&av_id, 3).await;
    let magnets: Vec<crate::models::MagnetLink> = lookup
        .links
        .into_iter()
        .filter(|magnet| !magnet.magnet.is_empty())
        .collect();
    if magnets.is_empty() {
        state
            .favorites
            .touch_pending_magnet(user_id, &av_id, None)
            .await;
        return 0;
    }

    let mut work = row
        .work
        .and_then(|value| serde_json::from_value::<MergedWork>(value).ok())
        .unwrap_or_else(|| MergedWork {
            id: av_id.clone(),
            ..Default::default()
        });
    if work.id.is_empty() {
        work.id = av_id.clone();
    }
    work.magnets = magnets;
    let _ = state
        .favorites
        .enqueue_push_work(
            user_id,
            &av_id,
            "favorite",
            &actress_name,
            &mode,
            Some(&work),
        )
        .await;
    let _ = state.favorites.delete_pending_magnet(user_id, &av_id).await;
    1
}

pub async fn check_pending_push_magnets(state: &Arc<AppState>) {
    if !state.config.push_enabled_global {
        return;
    }
    let pending = state.favorites.get_pending_magnets(200).await;
    if !pending.is_empty() {
        let results: Vec<usize> = stream::iter(pending.into_iter().map(|row| {
            let state = state.clone();
            async move { probe_pending_magnet(&state, row).await }
        }))
        .buffer_unordered(MAX_CONCURRENT_QUERIES)
        .collect()
        .await;
        let found: usize = results.into_iter().sum();
        if found > 0 {
            tracing::info!("磁力探查完成: 推送 {found} 部新作");
        }
    }
    let _ = state
        .favorites
        .cleanup_pending_magnets(state.config.push_magnet_watch_ttl, None)
        .await;
}

pub async fn check_and_push_series_works(state: &Arc<AppState>) {
    if !state.config.push_enabled_global {
        return;
    }
    tracing::info!("开始检查系列订阅推送");
    let subs = state.favorites.get_all_series_subscriptions().await;
    if subs.is_empty() {
        return;
    }
    let total: usize = stream::iter(subs.into_iter().map(|sub| {
        let state = state.clone();
        async move {
            let user_id = sub.user_id;
            let config = &state.config;
            if !config.allowed_user_ids.is_empty() && !config.allowed_user_ids.contains(&user_id) {
                return 0;
            }
            let settings = state.favorites.get_push_settings(user_id).await;
            let Some(mode) = series_push_mode(&settings) else {
                return 0;
            };
            let ids: Vec<String> = state
                .service
                .get_series_latest_ids(&sub.series_id, 10)
                .await;
            let mut discovered = 0;
            for av_id in ids {
                if state
                    .favorites
                    .enqueue_push_work(user_id, &av_id, "series", &sub.series_id, &mode, None)
                    .await
                {
                    discovered += 1;
                }
            }
            discovered
        }
    }))
    .buffer_unordered(MAX_CONCURRENT_QUERIES)
    .collect::<Vec<usize>>()
    .await
    .into_iter()
    .sum();
    if total > 0 {
        tracing::info!("发现 {total} 条系列订阅新作品");
    }
}

async fn send_new_work_notification_inner(
    state: &Arc<AppState>,
    user_id: i64,
    actress_name: &str,
    work: &MergedWork,
    guard: Option<&DeliveryGuard<'_>>,
) -> Result<Message, PushSendError> {
    let lang = state.favorites.get_user_language(user_id).await;
    let translator = make_translator(state, &lang);
    let (caption, keyboard) =
        format_push_notification(actress_name, work, &state.callback, &translator);
    let img_url = work.img.trim();
    if img_url.is_empty() {
        guard_check(guard).await?;
        return state
            .telegram
            .send_message(user_id, &caption, Some("HTML"), Some(&keyboard), true)
            .await
            .map_err(PushSendError::from);
    }

    let bytes = tokio::time::timeout(
        Duration::from_secs(10),
        state
            .cover_cache
            .get_or_download(img_url, &state.config.proxy_addr),
    )
    .await
    .unwrap_or(None);
    let Some(bytes) = bytes else {
        guard_check(guard).await?;
        return state
            .telegram
            .send_message(user_id, &caption, Some("HTML"), Some(&keyboard), true)
            .await
            .map_err(PushSendError::from);
    };

    guard_check(guard).await?;
    match state
        .telegram
        .send_photo(
            user_id,
            PhotoInput::Bytes(bytes),
            &caption,
            Some("HTML"),
            Some(&keyboard),
        )
        .await
    {
        Ok(message) => Ok(message),
        Err(err) => {
            if !err.is_bad_request() {
                return Err(PushSendError::Telegram(err));
            }
            tracing::debug!("发送推送图片失败，回退到文本: {err}");
            guard_check(guard).await?;
            state
                .telegram
                .send_message(user_id, &caption, Some("HTML"), Some(&keyboard), true)
                .await
                .map_err(PushSendError::from)
        }
    }
}

async fn send_digest_message_inner(
    state: &Arc<AppState>,
    user_id: i64,
    items: &[DigestItem],
    guard: Option<&DeliveryGuard<'_>>,
) -> Result<Message, PushSendError> {
    let lang = state.favorites.get_user_language(user_id).await;
    let translator = make_translator(state, &lang);
    let date_label = now_str("%Y-%m-%d");
    let (text, keyboard) = format_digest(items, &date_label, &state.callback, &translator);
    guard_check(guard).await?;
    state
        .telegram
        .send_message(user_id, &text, Some("HTML"), Some(&keyboard), true)
        .await
        .map_err(PushSendError::from)
}

async fn deliver_batch(
    state: &Arc<AppState>,
    deliveries: &[PushDelivery],
) -> Result<Message, PushSendError> {
    let first = &deliveries[0];
    let guard = DeliveryGuard {
        state,
        deliveries,
        first,
    };
    let mut items: Vec<DigestItem> = Vec::with_capacity(deliveries.len());
    for item in deliveries {
        let work = match item.work.as_ref() {
            Some(work) => work.clone(),
            None => {
                let meta = state.service.get_av_meta(&item.av_id).await;
                if meta.title.trim().is_empty() && meta.img.trim().is_empty() {
                    return Err(PushSendError::Other(format!(
                        "作品 {} 暂无详情",
                        item.av_id
                    )));
                }
                MergedWork {
                    id: item.av_id.clone(),
                    title: meta.title,
                    img: meta.img,
                    date: meta.date,
                    url: meta.url,
                    magnets: meta.magnets,
                }
            }
        };
        items.push(DigestItem {
            source_type: item.source_type.clone(),
            source_name: item.source_name.clone(),
            work,
        });
    }

    if first.mode == "digest" {
        send_digest_message_inner(state, first.user_id, &items, Some(&guard)).await
    } else {
        send_new_work_notification_inner(
            state,
            first.user_id,
            &first.source_name,
            &items[0].work,
            Some(&guard),
        )
        .await
    }
}

fn describe_failure(err: &PushSendError) -> String {
    match err {
        PushSendError::Telegram(telegram_err) => {
            let type_name = match telegram_err {
                TelegramError::BadRequest(_) => "BadRequest",
                TelegramError::Network(_) => "NetworkError",
                TelegramError::Api { code, .. } if *code == Some(403) => "Forbidden",
                TelegramError::Api { .. } => "TelegramError",
            };
            format!("{type_name}: {telegram_err}")
        }
        PushSendError::Other(message) => format!("RuntimeError: {message}"),
        PushSendError::NoLongerCurrent => "RuntimeError: delivery is no longer current".to_string(),
    }
}

async fn handle_delivery_failure(
    state: &Arc<AppState>,
    deliveries: &[PushDelivery],
    err: &PushSendError,
) {
    let error_text = describe_failure(err);
    let (delay, rate_limited, permanent) = match err {
        PushSendError::Telegram(telegram_err) => {
            let rate_limited = matches!(
                telegram_err,
                TelegramError::Api {
                    retry_after: Some(_),
                    ..
                }
            );
            let delay = if rate_limited {
                telegram_err.retry_after().map(|value| value.max(1.0))
            } else {
                None
            };
            let permanent = telegram_err.is_bad_request()
                || matches!(
                    telegram_err,
                    TelegramError::Api {
                        code: Some(403),
                        ..
                    }
                );
            (delay, rate_limited, permanent)
        }
        _ => (None, false, false),
    };
    let _ = state
        .favorites
        .retry_push_delivery(
            deliveries,
            &error_text,
            delay,
            rate_limited,
            permanent,
            None,
        )
        .await;
    if let Some(first) = deliveries.first() {
        tracing::warn!("推送用户 {} 失败: {error_text}", first.user_id);
    }
}

pub async fn dispatch_push_outbox(state: &Arc<AppState>) {
    if !state.config.push_enabled_global {
        return;
    }
    if quiet_now(&state.config, None) {
        tracing::debug!("安静时段，暂缓推送");
        return;
    }
    if state.config.push_digest_enabled {
        state
            .favorites
            .release_push_digests(Some(state.config.push_digest_interval))
            .await;
    }

    loop {
        if !state.config.push_enabled_global {
            break;
        }
        let lease_secs = PUSH_LEASE_SECONDS.max(1) as u64;
        let deadline =
            tokio::time::Instant::now() + Duration::from_secs(lease_secs.saturating_sub(10).max(1));
        let allowed = if state.config.allowed_user_ids.is_empty() {
            None
        } else {
            Some(&state.config.allowed_user_ids)
        };
        let deliveries = state
            .favorites
            .claim_push_outbox(
                None,
                PUSH_LEASE_SECONDS as f64,
                allowed,
                state.config.push_digest_enabled,
            )
            .await;
        if deliveries.is_empty() {
            return;
        }
        let first_user_id = deliveries[0].user_id;

        let result = tokio::time::timeout_at(deadline, deliver_batch(state, &deliveries)).await;
        match result {
            Ok(Ok(_message)) => {
                if !state
                    .favorites
                    .confirm_push_delivery(&deliveries, None)
                    .await
                {
                    tracing::warn!("推送用户 {first_user_id} 的发送已确认，但队列租约已失效");
                }
            }
            Ok(Err(PushSendError::NoLongerCurrent)) => {
                state.favorites.release_push_delivery(&deliveries).await;
            }
            Ok(Err(err)) => {
                handle_delivery_failure(state, &deliveries, &err).await;
            }
            Err(_) => {
                let err = PushSendError::Other("推送发送超时".to_string());
                handle_delivery_failure(state, &deliveries, &err).await;
            }
        }
    }
}

pub async fn check_and_send_digests(state: &Arc<AppState>) {
    if !(state.config.push_enabled_global && state.config.push_digest_enabled) {
        return;
    }
    state.favorites.release_push_digests(None).await;
    dispatch_push_outbox(state).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BotConfig;
    use crate::telegram::{Chat, User};
    use serde_json::{Value, json};

    struct Mock {
        base_url: String,
        calls: Arc<parking_lot::Mutex<Vec<(String, Value)>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Mock {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    async fn start_mock() -> Mock {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let calls = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let calls_bg = calls.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let calls = calls_bg.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let header_end;
                    loop {
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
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
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = serde_json::from_str::<Value>(&String::from_utf8_lossy(
                        &buf[header_end..header_end + len],
                    ))
                    .unwrap_or(Value::Null);
                    let first = headers.lines().next().unwrap_or("");
                    let path = first.split_whitespace().nth(1).unwrap_or("");
                    let method = path.rsplit('/').next().unwrap_or("").to_string();
                    calls.lock().push((method.clone(), body.clone()));
                    let response = json!({
                        "ok": true,
                        "result": {"message_id": 50, "chat": {"id": 7, "type": "private"}}
                    })
                    .to_string();
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        response.len(),
                        response
                    );
                    let _ = stream.write_all(reply.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        Mock {
            base_url: format!("http://{addr}"),
            calls,
            task,
        }
    }

    async fn mock_state(mock: &Mock) -> (Arc<AppState>, tempfile::TempDir) {
        let dir = tempfile::TempDir::new().unwrap();
        let cfg = BotConfig::test_default(dir.path().join("p.db").to_string_lossy().into_owned());
        let base = crate::app::AppState::new_for_test(cfg).await.unwrap();
        let state = Arc::new(AppState {
            config: base.config.clone(),
            service: base.service.clone(),
            favorites: base.favorites.clone(),
            search_cache: base.search_cache.clone(),
            callback: base.callback.clone(),
            telegram: crate::telegram::TelegramClient::new("test-token", "")
                .unwrap()
                .with_base_url(mock.base_url.clone()),
            activity: base.activity.clone(),
            cover_cache: base.cover_cache.clone(),
            start_time: base.start_time,
            start_unix: base.start_unix,
        });
        (state, dir)
    }

    fn update_with(text: &str) -> Update {
        Update {
            update_id: 1,
            message: Some(Message {
                message_id: 1,
                chat: Chat {
                    id: 7,
                    chat_type: "private".to_string(),
                    ..Default::default()
                },
                from: Some(User {
                    id: 7,
                    first_name: "T".to_string(),
                    language_code: Some("zh".to_string()),
                    ..Default::default()
                }),
                text: Some(text.to_string()),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn push_usage_and_mode_cards_are_rich_v3() {
        let mock = start_mock().await;
        let (state, _dir) = mock_state(&mock).await;

        // Unknown argument → v3 usage card with tag_push title and default keyboard.
        let update = update_with("/push maybe");
        push_toggle_cmd(
            &state,
            &update,
            update.message.as_ref().unwrap(),
            &["maybe".to_string()],
        )
        .await;
        let calls = mock.calls.lock().clone();
        let sent = calls
            .iter()
            .find(|(m, _)| m == "sendRichMessage")
            .expect("rich send");
        let html = sent.1["rich_message"]["html"].as_str().unwrap();
        assert!(html.starts_with("<h3>📬 推送</h3>"), "{html}");
        assert!(
            html.contains("<p>用法：<code>/push [on|digest|off]</code></p>"),
            "{html}"
        );
        assert!(!html.contains("〔"), "{html}");
        let kb = &sent.1["reply_markup"]["inline_keyboard"];
        assert_eq!(kb[0][0]["callback_data"], json!("nav:page:settings"));
        assert!(kb[0][0].get("style").is_none());
        assert!(kb[0][1].get("style").is_none());

        // Valid argument → v3 confirmation card, persisting the mode.
        mock.calls.lock().clear();
        let update = update_with("/push off");
        push_toggle_cmd(
            &state,
            &update,
            update.message.as_ref().unwrap(),
            &["off".to_string()],
        )
        .await;
        let calls = mock.calls.lock().clone();
        let sent = calls
            .iter()
            .find(|(m, _)| m == "sendRichMessage")
            .expect("rich send");
        let html = sent.1["rich_message"]["html"].as_str().unwrap();
        assert!(html.starts_with("<h3>📬 推送</h3>"), "{html}");
        assert!(html.contains("<p>"), "{html}");
        assert!(!html.contains("〔"), "{html}");
        assert_eq!(state.favorites.get_push_settings(7).await.push_mode, "off");
        // send_replace on a fresh message sends rich; the old session message is deleted.
        assert!(calls.iter().any(|(m, _)| m == "deleteMessage"));
    }
}
