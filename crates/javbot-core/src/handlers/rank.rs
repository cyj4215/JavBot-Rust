use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::rankings::{
    RANK_MAX_ENTRIES, RANK_PAGE_SIZE, RANK_SOURCE_PAGE_SIZE, build_rank_keyboard, format_rankings,
    rank_last_page,
};
use crate::formatters::ui::TranslateFn;
use crate::handlers::common::{lang_for_update, make_translator, send_photo_with_fallback};
use crate::handlers::search::{parse_decimal_i64, run_search_reply};
use crate::models::ActorSearchResult;
use crate::navigation::encode_nav;
use crate::telegram::{CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, Message, Update};
use crate::util::html::escape_html;
use futures_util::future::join_all;
use std::collections::HashMap;
use std::sync::Arc;

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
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
    InlineKeyboardMarkup::new(vec![
        vec![InlineKeyboardButton::callback(t("rank_retry", &[]), retry)],
        vec![InlineKeyboardButton::callback(
            t("nav_menu", &[]),
            encode_nav("menu", &[]),
        )],
    ])
}

async fn load_rank_page(
    state: &Arc<AppState>,
    limit: i64,
    page: i64,
    t: TranslateFn<'_>,
    destination: &str,
) -> (Vec<ActorSearchResult>, String, InlineKeyboardMarkup) {
    let limit_usize = limit.max(1) as usize;
    if destination == "rookie" {
        let entries = state.service.get_recent_debut_actresses().await;
        if entries.is_empty() {
            return (
                Vec::new(),
                t("rookie_error", &[]),
                rank_error_keyboard(limit, page, t, destination),
            );
        }
        let last_page = ((entries.len() as i64 - 1) / limit.max(1)) + 1;
        let page = page.min(last_page).max(1);
        let start = (page - 1) as usize * limit_usize;
        let end = (page as usize * limit_usize).min(entries.len());
        let stars = if start < entries.len() {
            entries[start..end].to_vec()
        } else {
            Vec::new()
        };
        let has_next = entries.len() > page as usize * limit_usize;
        let text = format_rankings(&stars, page as usize, limit_usize, t, destination);
        let keyboard =
            build_rank_keyboard(limit_usize, page as usize, false, t, destination, has_next);
        return (stars, text, keyboard);
    }

    let start = (page.max(1) - 1) as usize * limit_usize;
    let end = (start + limit_usize).min(RANK_MAX_ENTRIES);
    let first_page = start / RANK_SOURCE_PAGE_SIZE;
    let mut offset = start % RANK_SOURCE_PAGE_SIZE;
    let last_page = end.saturating_sub(1) / RANK_SOURCE_PAGE_SIZE;
    let mut stars: Vec<ActorSearchResult> = Vec::new();
    let mut has_next = true;
    for source_page_index in first_page..=last_page {
        let source_page = source_page_index + 1;
        let source_stars = state
            .service
            .get_hot_star_rankings(RANK_SOURCE_PAGE_SIZE, source_page as i64)
            .await;
        if source_stars.is_empty() {
            return (
                Vec::new(),
                t("rank_still_loading", &[]),
                rank_error_keyboard(limit, page, t, destination),
            );
        }
        let remaining = limit_usize.saturating_sub(stars.len());
        let take_end = (offset + remaining).min(RANK_SOURCE_PAGE_SIZE);
        let slice_start = offset.min(source_stars.len());
        let slice_end = take_end.min(source_stars.len());
        if slice_start < slice_end {
            stars.extend(source_stars[slice_start..slice_end].iter().cloned());
        }
        offset = 0;
        if source_stars.len() < RANK_SOURCE_PAGE_SIZE {
            has_next = end < source_page_index * RANK_SOURCE_PAGE_SIZE + source_stars.len();
            break;
        }
    }
    has_next = has_next && stars.len() == limit_usize;
    let text = format_rankings(&stars, page as usize, limit_usize, t, destination);
    let keyboard = build_rank_keyboard(limit_usize, page as usize, false, t, destination, has_next);
    (stars, text, keyboard)
}

fn set_rank_choices(
    state: &Arc<AppState>,
    msg: &Message,
    user_id: i64,
    stars: &[ActorSearchResult],
    page: i64,
    limit: i64,
) {
    let Some(session) = state.activity.get(user_id) else {
        return;
    };
    if session.chat_id != msg.chat.id {
        return;
    }
    let mut choices: HashMap<i64, String> = HashMap::new();
    for (index, star) in stars.iter().enumerate() {
        let number = (page - 1) * limit + index as i64 + 1;
        choices.insert(number, star.name.clone());
    }
    let back_nav = encode_nav(
        "rank",
        &[("page", &page.to_string()), ("limit", &limit.to_string())],
    );
    state
        .activity
        .set_rank_state(user_id, choices, Some(back_nav));
}

pub async fn send_rank_avatars_for_page(
    state: &Arc<AppState>,
    msg: &Message,
    stars: &[ActorSearchResult],
    page: i64,
    limit: i64,
) -> Vec<Message> {
    if !state.config.rank_feature_avatars {
        return Vec::new();
    }
    let avatar_limit = state.config.rank_avatar_limit.max(1) as usize;
    let proxy = state.config.proxy_addr.as_str();
    let mut targets: Vec<(String, String)> = Vec::new();
    for (idx, star) in stars.iter().enumerate() {
        if targets.len() >= avatar_limit {
            break;
        }
        let img = star.avatar.trim();
        if img.is_empty() {
            continue;
        }
        let name = escape_html(&star.name);
        let rank_no = (page - 1) * limit.clamp(1, 50) + idx as i64 + 1;
        targets.push((img.to_string(), format!("<b>#{rank_no} {name}</b>")));
    }
    if targets.is_empty() {
        return Vec::new();
    }
    let _ = join_all(
        targets
            .iter()
            .map(|(img, _)| state.cover_cache.get_or_download(img, proxy)),
    )
    .await;
    let mut sent_messages = Vec::new();
    for (img, caption) in targets {
        match send_photo_with_fallback(state, msg.chat.id, Some(&img), &caption, None, true).await {
            Ok(sent) => sent_messages.push(sent),
            Err(err) => tracing::debug!("发送排行榜头像失败: {err}"),
        }
    }
    sent_messages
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

    let (stars, text, keyboard) = load_rank_page(state, limit, page, t, destination).await;
    if let Err(err) = state
        .activity
        .send_replace(
            &state.telegram,
            msg,
            user.id,
            SessionForm::Text,
            &text,
            None,
            Some(&keyboard),
        )
        .await
    {
        tracing::error!("{destination} send failed: {err}");
    }
    if destination == "rank" {
        set_rank_choices(state, msg, user.id, &stars, page, limit);
        if state.config.rank_feature_avatars {
            let sent = send_rank_avatars_for_page(state, msg, &stars, page, limit).await;
            for message in sent {
                state.activity.attach(user.id, message.message_id);
            }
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
    let (stars, text, keyboard) = load_rank_page(state, limit, page, t, destination).await;
    let q_data = q.data.as_deref().unwrap_or("");
    if let Err(err) = state
        .activity
        .show_text(
            &state.telegram,
            q_data,
            msg,
            user.id,
            &text,
            Some(&keyboard),
            false,
        )
        .await
    {
        tracing::error!("{destination} callback failed: {err}");
    }
    if destination == "rank" {
        set_rank_choices(state, msg, user.id, &stars, page, limit);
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
