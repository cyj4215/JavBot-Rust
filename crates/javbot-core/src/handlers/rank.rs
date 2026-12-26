use crate::activity::{ActivitySession, SessionForm};
use crate::app::AppState;
use crate::callback::CallbackStore;
use crate::formatters::rankings::{
    RANK_MAX_ENTRIES, RANK_PAGE_SIZE, RANK_SOURCE_PAGE_SIZE, RankDisplayEntry, build_rank_keyboard,
    format_rankings, rank_last_page,
};
use crate::formatters::ui::TranslateFn;
use crate::handlers::common::{
    lang_for_update, make_translator, send_photo_with_fallback, waiting_reply,
};
use crate::handlers::search::{parse_decimal_i64, run_search_reply};
use crate::models::ActorSearchResult;
use crate::navigation::encode_nav;
use crate::services::sources::rank::RookieEntry;
use crate::telegram::{CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, Message, Update};
use crate::util::html::escape_html;
use futures_util::future::{FutureExt, join_all};
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn rookie_meta(entry: &RookieEntry, t: TranslateFn<'_>) -> Option<String> {
    let works = entry.works_count?;
    let debut = entry.debut.trim();
    if debut.is_empty() {
        return None;
    }
    Some(t("rank_rookie_meta", &[debut, &works.to_string()]))
}

fn rookie_display_entry(entry: RookieEntry, t: TranslateFn<'_>) -> RankDisplayEntry {
    let meta = rookie_meta(&entry, t);
    RankDisplayEntry {
        star: ActorSearchResult {
            name: entry.name,
            url: entry.url,
            avatar: entry.avatar,
        },
        meta,
    }
}

fn rank_error_keyboard(
    limit: i64,
    page: i64,
    t: TranslateFn<'_>,
    destination: &str,
) -> InlineKeyboardMarkup {
    let retry_page = if destination == "rookie" { 1 } else { page };
    let retry = encode_nav(
        destination,
        &[
            ("page", &retry_page.to_string()),
            ("limit", &limit.to_string()),
        ],
    );
    let (other_destination, other_key) = if destination == "rank" {
        ("rookie", "menu_rookie")
    } else {
        ("rank", "menu_rank")
    };
    InlineKeyboardMarkup::new(vec![
        vec![InlineKeyboardButton::callback(t("rank_retry", &[]), retry)],
        vec![
            InlineKeyboardButton::callback(
                t(other_key, &[]),
                encode_nav(other_destination, &[("page", "1")]),
            ),
            InlineKeyboardButton::callback(t("nav_menu", &[]), encode_nav("menu", &[])),
        ],
    ])
}

struct RankPageView {
    entries: Vec<RankDisplayEntry>,
    text: String,
    keyboard: InlineKeyboardMarkup,
    page: i64,
    limit: i64,
}

struct AvatarCard {
    rank_no: i64,
    image_url: String,
    caption: String,
    keyboard: InlineKeyboardMarkup,
}

fn avatar_caption(rank_no: i64, name: &str, meta: Option<&str>, destination: &str) -> String {
    // Keep the escaped caption safely below Telegram's 1024-character limit.
    let name = take_chars(name.trim(), 80);
    let icon = if destination == "rookie" {
        "🌱"
    } else {
        "🏆"
    };
    let mut caption = format!(
        "<b>{icon} #{rank_no:02}</b>  <code>{}</code>",
        escape_html(&name)
    );
    if let Some(meta) = meta.map(str::trim).filter(|meta| !meta.is_empty()) {
        let meta = take_chars(meta, 80);
        caption.push_str(&format!("\n<i>{}</i>", escape_html(&meta)));
    }
    caption
}

fn build_avatar_cards(
    entries: &[RankDisplayEntry],
    page: i64,
    limit: i64,
    destination: &str,
    avatar_limit: usize,
    callback: &CallbackStore,
    t: TranslateFn<'_>,
) -> Vec<AvatarCard> {
    let limit = limit.clamp(1, 50);
    let page = page.max(1);
    let avatar_limit = avatar_limit.max(1);
    let back_nav = encode_nav(
        destination,
        &[("page", &page.to_string()), ("limit", &limit.to_string())],
    );
    let mut cards = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if cards.len() >= avatar_limit {
            break;
        }
        let image_url = entry.star.avatar.trim();
        let name = entry.star.name.trim();
        if image_url.is_empty() || name.is_empty() {
            continue;
        }
        let rank_no = (page - 1) * limit + index as i64 + 1;
        let payload = format!("{name}|src={back_nav}");
        let keyboard = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
            t("rank_view_profile_btn", &[]),
            callback.act_callback_data("favquery", &payload),
        )]]);
        cards.push(AvatarCard {
            rank_no,
            image_url: image_url.to_string(),
            caption: avatar_caption(rank_no, name, entry.meta.as_deref(), destination),
            keyboard,
        });
    }
    cards
}

async fn send_rank_avatars(
    state: &Arc<AppState>,
    msg: &Message,
    entries: &[RankDisplayEntry],
    page: i64,
    limit: i64,
    destination: &str,
    t: TranslateFn<'_>,
) -> Vec<Message> {
    if !state.config.rank_feature_avatars {
        return Vec::new();
    }
    let cards = build_avatar_cards(
        entries,
        page,
        limit,
        destination,
        state.config.rank_avatar_limit.max(1) as usize,
        &state.callback,
        t,
    );
    if cards.is_empty() {
        return Vec::new();
    }
    crate::util::perf::stage("avatars", async move {
        let proxy = state.config.proxy_addr.as_str();
        let _ = join_all(
            cards
                .iter()
                .map(|card| state.cover_cache.get_or_download(&card.image_url, proxy)),
        )
        .await;
        let mut sent_messages = Vec::new();
        for card in cards {
            match send_photo_with_fallback(
                state,
                msg.chat.id,
                Some(&card.image_url),
                &card.caption,
                Some(&card.keyboard),
                true,
            )
            .await
            {
                Ok(sent) => sent_messages.push(sent),
                Err(err) => tracing::debug!("发送排行榜头像失败: rank={} err={err}", card.rank_no),
            }
        }
        sent_messages
    })
    .await
}

fn rank_choices(entries: &[RankDisplayEntry], page: i64, limit: i64) -> HashMap<i64, String> {
    let limit = limit.max(1);
    let mut choices: HashMap<i64, String> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let number = (page - 1) * limit + index as i64 + 1;
        choices.insert(number, entry.star.name.clone());
    }
    choices
}

fn rank_back_nav(page: i64, limit: i64) -> String {
    encode_nav(
        "rank",
        &[("page", &page.to_string()), ("limit", &limit.to_string())],
    )
}

/// Plain HTML status card (error / still loading): title, source, then body.
fn rank_status_text(t: TranslateFn<'_>, destination: &str, page: i64, body_key: &str) -> String {
    let title_key = if destination == "rank" {
        "rank_title"
    } else {
        "rookie_title"
    };
    let source = t(&format!("{destination}_source"), &[&page.to_string()]);
    format!(
        "<b>{}</b>\n<i>{source}</i>\n\n{}",
        t(title_key, &[]),
        t(body_key, &[])
    )
}

/// Insert a cache/stale note as its own `<i>…</i>` line right after the plain
/// HTML card's `<b>…</b>` title line; the rest of the card is left untouched.
fn insert_note_after_title(html: &str, note: &str) -> String {
    if let Some(pos) = html.find("</b>") {
        let cut = pos + "</b>".len();
        return format!("{}\n<i>{note}</i>{}", &html[..cut], &html[cut..]);
    }
    format!("<i>{note}</i>\n{html}")
}

/// Attachment ids owned by the active page (everything after the main list
/// message). Empty when the callback does not belong to that active message.
fn stale_attachment_ids(session: &ActivitySession, chat_id: i64, message_id: i64) -> Vec<i64> {
    if session.chat_id != chat_id || session.message_ids.first() != Some(&message_id) {
        return Vec::new();
    }
    session.message_ids.iter().skip(1).copied().collect()
}

fn attached_message_ids(state: &Arc<AppState>, user_id: i64, msg: &Message) -> Vec<i64> {
    state
        .activity
        .get(user_id)
        .map(|session| stale_attachment_ids(&session, msg.chat.id, msg.message_id))
        .unwrap_or_default()
}

/// Delete the previous page's attachment messages and detach them from the
/// session so only the current page's cards stay in the chat.
async fn clear_attachments(state: &Arc<AppState>, user_id: i64, chat_id: i64, message_ids: &[i64]) {
    if message_ids.is_empty() {
        return;
    }
    for message_id in message_ids {
        let _ = state.telegram.delete_message(chat_id, *message_id).await;
    }
    state.activity.detach(user_id, message_ids);
}

fn set_rank_choices(
    state: &Arc<AppState>,
    msg: &Message,
    user_id: i64,
    entries: &[RankDisplayEntry],
    page: i64,
    limit: i64,
) {
    let Some(session) = state.activity.get(user_id) else {
        return;
    };
    if session.chat_id != msg.chat.id {
        return;
    }
    state.activity.set_rank_state(
        user_id,
        rank_choices(entries, page, limit),
        Some(rank_back_nav(page, limit)),
    );
}

async fn load_rank_page(
    state: &Arc<AppState>,
    limit: i64,
    page: i64,
    t: TranslateFn<'_>,
    destination: &str,
) -> RankPageView {
    let limit_usize = limit.max(1) as usize;
    if destination == "rookie" {
        let rookies = state.service.get_recent_debut_actresses().await;
        if rookies.is_empty() {
            return RankPageView {
                entries: Vec::new(),
                text: rank_status_text(t, destination, page, "rookie_error"),
                keyboard: rank_error_keyboard(limit, page, t, destination),
                page,
                limit,
            };
        }
        let last_page = ((rookies.len() as i64 - 1) / limit.max(1)) + 1;
        let page = page.min(last_page).max(1);
        let start = (page - 1) as usize * limit_usize;
        let end = (page as usize * limit_usize).min(rookies.len());
        let has_next = rookies.len() > page as usize * limit_usize;
        let entries: Vec<RankDisplayEntry> = rookies
            .into_iter()
            .skip(start)
            .take(end.saturating_sub(start))
            .map(|entry| rookie_display_entry(entry, t))
            .collect();
        let text = format_rankings(&entries, page as usize, limit_usize, t, destination);
        let keyboard =
            build_rank_keyboard(limit_usize, page as usize, false, t, destination, has_next);
        return RankPageView {
            entries,
            text,
            keyboard,
            page,
            limit,
        };
    }

    let start = (page.max(1) - 1) as usize * limit_usize;
    let end = (start + limit_usize).min(RANK_MAX_ENTRIES);
    let first_page = start / RANK_SOURCE_PAGE_SIZE;
    let mut offset = start % RANK_SOURCE_PAGE_SIZE;
    let last_page = end.saturating_sub(1) / RANK_SOURCE_PAGE_SIZE;
    let mut entries: Vec<RankDisplayEntry> = Vec::new();
    let mut has_next = true;
    let mut cached = false;
    for source_page_index in first_page..=last_page {
        let source_page = source_page_index + 1;
        let mut source_stars = state
            .service
            .get_hot_star_rankings(RANK_SOURCE_PAGE_SIZE, source_page as i64)
            .await;
        if source_stars.is_empty() {
            let cached_stars = state
                .service
                .get_rank_cache(RANK_SOURCE_PAGE_SIZE, source_page as i64);
            if !cached_stars.is_empty() {
                source_stars = cached_stars;
                cached = true;
            }
        }
        if source_stars.is_empty() {
            return RankPageView {
                entries: Vec::new(),
                text: rank_status_text(t, destination, page, "rank_still_loading"),
                keyboard: rank_error_keyboard(limit, page, t, destination),
                page,
                limit,
            };
        }
        let remaining = limit_usize.saturating_sub(entries.len());
        let take_end = (offset + remaining).min(RANK_SOURCE_PAGE_SIZE);
        let slice_start = offset.min(source_stars.len());
        let slice_end = take_end.min(source_stars.len());
        if slice_start < slice_end {
            entries.extend(
                source_stars[slice_start..slice_end]
                    .iter()
                    .cloned()
                    .map(RankDisplayEntry::from_star),
            );
        }
        offset = 0;
        if source_stars.len() < RANK_SOURCE_PAGE_SIZE {
            has_next = end < source_page_index * RANK_SOURCE_PAGE_SIZE + source_stars.len();
            break;
        }
    }
    has_next = has_next && entries.len() == limit_usize;
    let mut text = format_rankings(&entries, page as usize, limit_usize, t, destination);
    if cached {
        text = insert_note_after_title(&text, &t("rank_cached", &[]));
    }
    let keyboard = build_rank_keyboard(limit_usize, page as usize, false, t, destination, has_next);
    RankPageView {
        entries,
        text,
        keyboard,
        page,
        limit,
    }
}

async fn load_rank_page_safe(
    state: &Arc<AppState>,
    chat_id: i64,
    limit: i64,
    page: i64,
    t: TranslateFn<'_>,
    destination: &str,
) -> RankPageView {
    // Best-effort typing feedback before fetching the hot/rookie ranking.
    let _ = state.telegram.send_chat_action(chat_id, "typing").await;
    match AssertUnwindSafe(load_rank_page(state, limit, page, t, destination))
        .catch_unwind()
        .await
    {
        Ok(view) => view,
        Err(_) => {
            tracing::error!("{destination} fetch failed");
            let error_key = format!("{destination}_error");
            RankPageView {
                entries: Vec::new(),
                text: rank_status_text(t, destination, page, &error_key),
                keyboard: rank_error_keyboard(limit, page, t, destination),
                page,
                limit,
            }
        }
    }
}

async fn send_rank_card(
    state: &Arc<AppState>,
    update: &Update,
    msg: &Message,
    destination: &str,
    args: &[String],
) {
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let trans = make_translator(state, &lang);
    let t: TranslateFn<'_> = &trans;
    let mut limit = state.config.rank_limit_default;
    if destination == "rank" {
        limit = limit.min(RANK_PAGE_SIZE as i64);
    }
    let mut page = state.config.rank_page_default;
    if let Some(value) = args.first().and_then(|arg| parse_decimal_i64(arg)) {
        limit = value;
    }
    if let Some(value) = args.get(1).and_then(|arg| parse_decimal_i64(arg)) {
        page = value;
    }
    limit = limit.clamp(1, 50);
    page = if destination == "rank" {
        page.max(1).min(rank_last_page(limit as usize) as i64)
    } else {
        page.max(1)
    };

    let loading_key = if destination == "rookie" {
        "rookie_loading"
    } else {
        "rank_loading"
    };
    let waiting = waiting_reply(state, msg, state.service.i18n.t(loading_key, &lang)).await;
    let view = load_rank_page_safe(state, msg.chat.id, limit, page, t, destination).await;
    if let Err(err) = state
        .activity
        .send_replace(
            &state.telegram,
            msg,
            user.id,
            SessionForm::Text,
            &view.text,
            None,
            Some(&view.keyboard),
        )
        .await
    {
        tracing::error!("{destination} send failed: {err}");
    }
    drop(waiting);
    if destination == "rank" {
        set_rank_choices(state, msg, user.id, &view.entries, view.page, view.limit);
    }
    if state.config.rank_feature_avatars {
        let sent = send_rank_avatars(
            state,
            msg,
            &view.entries,
            view.page,
            view.limit,
            destination,
            t,
        )
        .await;
        for message in sent {
            state.activity.attach(user.id, message.message_id);
        }
    }
}

pub async fn rank_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, args: &[String]) {
    send_rank_card(state, update, msg, "rank", args).await;
}

pub async fn rookie_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, args: &[String]) {
    send_rank_card(state, update, msg, "rookie", args).await;
}

pub async fn rank_page_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    page: i64,
    limit: i64,
    destination: &str,
) {
    let _ = state
        .telegram
        .answer_callback_query(&q.id, None, false)
        .await;
    let Some(user) = update.effective_user() else {
        return;
    };
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let trans = make_translator(state, &lang);
    let t: TranslateFn<'_> = &trans;
    let limit = limit.clamp(1, 50);
    let page = if destination == "rank" {
        page.max(1).min(rank_last_page(limit as usize) as i64)
    } else {
        page.max(1)
    };
    let loading_key = if destination == "rookie" {
        "rookie_loading"
    } else {
        "rank_loading"
    };
    let previous_attachments = attached_message_ids(state, user.id, msg);
    let waiting = waiting_reply(state, msg, state.service.i18n.t(loading_key, &lang)).await;
    let view = load_rank_page_safe(state, msg.chat.id, limit, page, t, destination).await;
    let q_data = q.data.as_deref().unwrap_or("");
    let updated = state
        .activity
        .show_text(
            &state.telegram,
            q_data,
            msg,
            user.id,
            &view.text,
            Some(&view.keyboard),
            false,
        )
        .await;
    if let Err(err) = &updated {
        tracing::error!("{destination} callback failed: {err}");
    }
    drop(waiting);
    if destination == "rank" {
        set_rank_choices(state, msg, user.id, &view.entries, view.page, view.limit);
    }
    if updated.is_ok() {
        // Page changes replace the previous page's photo cards (or a profile's
        // attached covers when returning) so only current attachments remain.
        clear_attachments(state, user.id, msg.chat.id, &previous_attachments).await;
        if state.config.rank_feature_avatars {
            let sent = send_rank_avatars(
                state,
                msg,
                &view.entries,
                view.page,
                view.limit,
                destination,
                t,
            )
            .await;
            for message in sent {
                state.activity.attach(user.id, message.message_id);
            }
        }
    }
}

pub async fn select_rank_number(
    state: &Arc<AppState>,
    update: &Update,
    msg: &Message,
    user_id: i64,
    number: i64,
) -> bool {
    let Some(session) = state.activity.get(user_id) else {
        return false;
    };
    if session.chat_id != msg.chat.id || session.rank_choices.is_empty() {
        return false;
    }
    if msg.chat.chat_type != "private" {
        let reply_ok = msg.reply_to_message.as_ref().is_some_and(|reply| {
            session
                .message_ids
                .first()
                .is_some_and(|first| reply.message_id == *first)
        });
        if !reply_ok {
            return false;
        }
    }
    let Some(star_name) = session.rank_choices.get(&number).cloned() else {
        let lang = lang_for_update(state, update).await;
        let min = session.rank_choices.keys().min().copied().unwrap_or(number);
        let max = session.rank_choices.keys().max().copied().unwrap_or(number);
        let text = state.service.i18n.tf(
            "rank_number_invalid",
            &lang,
            &[&min.to_string(), &max.to_string()],
        );
        if let Err(err) = state
            .telegram
            .send_message(msg.chat.id, &text, None, None, true)
            .await
        {
            tracing::error!("发送名次错误提示失败: {err}");
        }
        return true;
    };
    run_search_reply(
        state,
        msg,
        &star_name,
        Some(user_id),
        None,
        session.rank_back_nav.as_deref(),
        true,
    )
    .await;
    true
}

pub async fn rank_favorite_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
) {
    let _ = state
        .telegram
        .answer_callback_query(&q.id, None, false)
        .await;
    let lang = lang_for_update(state, update).await;
    let Some(user) = update.effective_user() else {
        return;
    };
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let waiting = match state
        .telegram
        .send_message(
            msg.chat.id,
            &state.service.i18n.t("action_loading", &lang),
            None,
            None,
            true,
        )
        .await
    {
        Ok(sent) => Some(sent),
        Err(err) => {
            tracing::debug!("发送收藏等待消息失败: {err}");
            None
        }
    };
    let added = state
        .favorites
        .add_favorite(user.id, payload, None, None)
        .await;
    let text = if added {
        state
            .service
            .i18n
            .tf("fav_added", &lang, &[&take_chars(payload, 140)])
    } else {
        state.service.i18n.t("fav_add_failed_alert", &lang)
    };
    if let Some(waiting) = waiting {
        if let Err(err) = state
            .telegram
            .edit_message_text(waiting.chat.id, waiting.message_id, &text, None, None, true)
            .await
        {
            tracing::debug!("编辑收藏结果失败，改为发送新消息: {err}");
            let _ = state
                .telegram
                .send_message(msg.chat.id, &text, None, None, true)
                .await;
        }
    } else {
        let _ = state
            .telegram
            .send_message(msg.chat.id, &text, None, None, true)
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::nav::decode_nav;
    use std::path::PathBuf;

    fn tf(key: &str, args: &[&str]) -> String {
        let template = match key {
            "rank_rookie_meta" => "📅 {} 出道 · 🎬 {} 部作品",
            "rank_view_profile_btn" => "👩 查看资料",
            "menu_rank" => "热门榜",
            "menu_rookie" => "新人榜",
            "rank_retry" => "🔄 重试",
            "nav_menu" => "主菜单",
            other => other,
        };
        let mut out = template.to_string();
        for arg in args {
            if let Some(pos) = out.find("{}") {
                out.replace_range(pos..pos + 2, arg);
            }
        }
        out
    }

    fn make_store(name: &str) -> (tempfile::TempDir, CallbackStore) {
        let dir = tempfile::tempdir().unwrap();
        let path: PathBuf = dir.path().join(name);
        let store = CallbackStore::new(604_800, path).unwrap();
        (dir, store)
    }

    #[test]
    fn rookie_meta_requires_debut_and_works() {
        let entry = RookieEntry {
            name: "Actress A".to_string(),
            url: "https://joyu-data.com/actress/a".to_string(),
            avatar: "https://img/a.jpg".to_string(),
            debut: "12-30".to_string(),
            works_count: Some(0),
        };
        assert_eq!(
            rookie_meta(&entry, &tf).as_deref(),
            Some("📅 12-30 出道 · 🎬 0 部作品")
        );
        let no_works = RookieEntry {
            works_count: None,
            ..entry.clone()
        };
        assert_eq!(rookie_meta(&no_works, &tf), None);
        let no_debut = RookieEntry {
            debut: "  ".to_string(),
            ..entry.clone()
        };
        assert_eq!(rookie_meta(&no_debut, &tf), None);
    }

    #[test]
    fn rookie_display_entry_maps_fields_and_meta() {
        let entry = RookieEntry {
            name: "Actress <A>".to_string(),
            url: "https://joyu-data.com/actress/a".to_string(),
            avatar: "https://img/a.jpg".to_string(),
            debut: "2025-12-30".to_string(),
            works_count: Some(3),
        };
        let display = rookie_display_entry(entry, &tf);
        assert_eq!(display.star.name, "Actress <A>");
        assert_eq!(display.star.url, "https://joyu-data.com/actress/a");
        assert_eq!(display.star.avatar, "https://img/a.jpg");
        assert_eq!(
            display.meta.as_deref(),
            Some("📅 2025-12-30 出道 · 🎬 3 部作品")
        );
    }

    #[test]
    fn rank_choices_and_back_nav_keep_numbering() {
        let entries = vec![
            RankDisplayEntry::from_star(ActorSearchResult {
                name: "A".to_string(),
                ..Default::default()
            }),
            RankDisplayEntry::from_star(ActorSearchResult {
                name: "B".to_string(),
                ..Default::default()
            }),
        ];
        let choices = rank_choices(&entries, 2, 10);
        assert_eq!(choices.get(&11).map(String::as_str), Some("A"));
        assert_eq!(choices.get(&12).map(String::as_str), Some("B"));
        assert_eq!(choices.len(), 2);
        assert_eq!(rank_back_nav(2, 10), "nav:page:rank:page:2:limit:10");
    }

    #[test]
    fn attachment_ids_skip_primary_and_detach_clears_previous_page_cards() {
        let activity = crate::activity::ActivityManager::new();
        activity.register(7, 70, 700, SessionForm::Text);
        activity.attach(7, 701);
        activity.attach(7, 702);
        let session = activity.get(7).expect("session");
        assert_eq!(stale_attachment_ids(&session, 70, 700), vec![701, 702]);
        // A callback from anything but the active list message owns no cards.
        assert!(stale_attachment_ids(&session, 70, 701).is_empty());
        assert!(stale_attachment_ids(&session, 99, 700).is_empty());

        // Detaching old cards never removes the primary list message, even when named.
        activity.detach(7, &[701, 702, 700]);
        let session = activity.get(7).expect("session");
        assert_eq!(session.message_ids, vec![700]);

        // The new page's cards can be attached after the cleanup.
        activity.attach(7, 703);
        let session = activity.get(7).expect("session");
        assert_eq!(stale_attachment_ids(&session, 70, 700), vec![703]);
    }

    #[test]
    fn avatar_caption_formats_rank_number_and_meta() {
        assert_eq!(
            avatar_caption(1, "Actress A", None, "rank"),
            "<b>🏆 #01</b>  <code>Actress A</code>"
        );
        assert_eq!(
            avatar_caption(
                21,
                "Actress <B>",
                Some("📅 12-30 出道 · 🎬 0 部作品"),
                "rank"
            ),
            "<b>🏆 #21</b>  <code>Actress &lt;B&gt;</code>\n<i>📅 12-30 出道 · 🎬 0 部作品</i>"
        );
        assert_eq!(
            avatar_caption(100, "Old", None, "rookie"),
            "<b>🌱 #100</b>  <code>Old</code>"
        );
        assert_eq!(
            avatar_caption(144, "Max", Some("  "), "rookie"),
            "<b>🌱 #144</b>  <code>Max</code>"
        );
        let long = "名".repeat(300);
        let capped = avatar_caption(1, &long, Some(&long), "rank");
        assert!(
            capped.chars().count() <= 1024,
            "caption len={}",
            capped.chars().count()
        );
        assert!(capped.contains("<b>🏆 #01</b>"));
        let hostile = "<".repeat(300);
        let capped = avatar_caption(1, &hostile, None, "rank");
        assert!(capped.chars().count() <= 1024);
        assert!(!capped.contains("<b><"));
    }

    #[test]
    fn avatar_cards_limit_skip_missing_and_build_profile_payload() {
        let (_dir, store) = make_store("callbacks.json");
        let entries = vec![
            RankDisplayEntry {
                star: ActorSearchResult {
                    name: "Actress <A>".to_string(),
                    avatar: " https://img/a.jpg ".to_string(),
                    ..Default::default()
                },
                meta: Some("2025-12-30 出道 · 3 部作品".to_string()),
            },
            RankDisplayEntry::from_star(ActorSearchResult {
                name: "No Avatar".to_string(),
                avatar: "   ".to_string(),
                ..Default::default()
            }),
            RankDisplayEntry::from_star(ActorSearchResult {
                name: "Actress B".to_string(),
                avatar: "https://img/b.jpg".to_string(),
                ..Default::default()
            }),
            RankDisplayEntry::from_star(ActorSearchResult {
                name: "Actress C".to_string(),
                avatar: "https://img/c.jpg".to_string(),
                ..Default::default()
            }),
        ];
        let cards = build_avatar_cards(&entries, 2, 10, "rookie", 2, &store, &tf);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].rank_no, 11);
        assert_eq!(cards[0].image_url, "https://img/a.jpg");
        assert_eq!(
            cards[0].caption,
            "<b>🌱 #11</b>  <code>Actress &lt;A&gt;</code>\n<i>2025-12-30 出道 · 3 部作品</i>"
        );
        // The missing-avatar slot neither consumes the limit nor shifts rank numbers.
        assert_eq!(cards[1].rank_no, 13);
        assert_eq!(cards[1].caption, "<b>🌱 #13</b>  <code>Actress B</code>");
        assert_eq!(cards[1].image_url, "https://img/b.jpg");

        let button = &cards[0].keyboard.inline_keyboard[0][0];
        assert_eq!(button.text, "👩 查看资料");
        let data = button.callback_data.as_deref().expect("callback data");
        assert!(data.starts_with("act:favquery:"));
        let token = data.strip_prefix("act:").unwrap();
        let payload = store
            .resolve_callback("favquery", token, false)
            .expect("signed payload");
        assert_eq!(payload, "Actress <A>|src=nav:page:rookie:page:2:limit:10");
        let (back_page, back_params) =
            decode_nav(payload.split_once("|src=").unwrap().1).expect("back nav");
        assert_eq!(back_page, "rookie");
        assert_eq!(back_params.get("page").map(String::as_str), Some("2"));
        assert_eq!(back_params.get("limit").map(String::as_str), Some("10"));

        // Hot ranking cards use the same pattern and return to the rank page.
        let hot = build_avatar_cards(&entries, 1, 10, "rank", 3, &store, &tf);
        assert_eq!(hot.len(), 3);
        assert_eq!(hot[0].rank_no, 1);
        assert_eq!(
            hot[0].caption,
            "<b>🏆 #01</b>  <code>Actress &lt;A&gt;</code>\n<i>2025-12-30 出道 · 3 部作品</i>"
        );
        let data = hot[0].keyboard.inline_keyboard[0][0]
            .callback_data
            .as_deref()
            .expect("callback data");
        let payload = store
            .resolve_callback("favquery", data.strip_prefix("act:").unwrap(), false)
            .expect("signed payload");
        assert_eq!(payload, "Actress <A>|src=nav:page:rank:page:1:limit:10");
    }

    #[test]
    fn status_card_is_plain_html_title_source_body() {
        let mut tf_all = |key: &str, args: &[&str]| match key {
            "rank_title" => "🏆 热门女优排行榜".to_string(),
            "rookie_title" => "🌱 近期出道女优".to_string(),
            "rank_source" => format!("📄 来源第 {} 页", args.first().unwrap_or(&"")),
            "rookie_source" => format!("📄 新人第 {} 页", args.first().unwrap_or(&"")),
            other => other.to_string(),
        };
        let t: TranslateFn<'_> = &mut tf_all;
        assert_eq!(
            rank_status_text(t, "rank", 3, "rank_error"),
            "<b>🏆 热门女优排行榜</b>\n<i>📄 来源第 3 页</i>\n\nrank_error"
        );
        assert_eq!(
            rank_status_text(t, "rookie", 2, "rookie_error"),
            "<b>🌱 近期出道女优</b>\n<i>📄 新人第 2 页</i>\n\nrookie_error"
        );
        assert_eq!(
            rank_status_text(t, "rank", 1, "rank_still_loading"),
            "<b>🏆 热门女优排行榜</b>\n<i>📄 来源第 1 页</i>\n\nrank_still_loading"
        );
    }

    #[test]
    fn cached_note_inserts_after_title_not_before_card() {
        let card = "<b>🏆 热门女优排行榜</b>\n<i>📄 来源第 1 页</i>\n\n<b>01</b>  <code>A</code>\n\n<i>💡 发送序号查看</i>\n\n<i>📄 来源第 1 页</i>";
        assert_eq!(
            insert_note_after_title(card, "💾 缓存提示"),
            "<b>🏆 热门女优排行榜</b>\n<i>💾 缓存提示</i>\n<i>📄 来源第 1 页</i>\n\n<b>01</b>  <code>A</code>\n\n<i>💡 发送序号查看</i>\n\n<i>📄 来源第 1 页</i>"
        );
        assert_eq!(insert_note_after_title("plain", "n"), "<i>n</i>\nplain");
    }

    #[test]
    fn error_keyboard_cross_links_and_retries() {
        let kb = rank_error_keyboard(20, 3, &tf, "rank");
        assert_eq!(kb.inline_keyboard.len(), 2);
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rank:page:3:limit:20")
        );
        assert_eq!(kb.inline_keyboard[1][0].text, "新人榜");
        assert_eq!(
            kb.inline_keyboard[1][0].callback_data.as_deref(),
            Some("nav:page:rookie:page:1")
        );
        assert_eq!(
            kb.inline_keyboard[1][1].callback_data.as_deref(),
            Some("nav:page:menu")
        );

        let kb = rank_error_keyboard(20, 3, &tf, "rookie");
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rookie:page:1:limit:20")
        );
        assert_eq!(kb.inline_keyboard[1][0].text, "热门榜");
        assert_eq!(
            kb.inline_keyboard[1][0].callback_data.as_deref(),
            Some("nav:page:rank:page:1")
        );
    }
}
