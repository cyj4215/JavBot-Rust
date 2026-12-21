use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::ui::TranslateFn;
use crate::formatters::{format_profile, work_metadata, work_source_url};
use crate::handlers::common::{lang_for_update, lang_for_user, make_translator, search_prompt};
use crate::navigation::encode_nav;
use crate::telegram::{
    CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, MediaGroupItem, Message, PhotoInput,
    Update,
};
use crate::util::av_code::contains_av_code;
use crate::util::html::{escape_html, escape_html_attr};
use crate::util::text::normalize_name;
use crate::util::timefmt;
use futures_util::future::join_all;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct PendingCancel {
    token: String,
    cancel: CancellationToken,
    lang: String,
}

static PENDING_QUERIES: LazyLock<Mutex<HashMap<i64, PendingCancel>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct PendingGuard {
    user_id: i64,
    token: String,
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        let mut map = PENDING_QUERIES.lock();
        let should_remove = map
            .get(&self.user_id)
            .map(|pending| pending.token == self.token)
            .unwrap_or(false);
        if should_remove {
            map.remove(&self.user_id);
        }
    }
}

fn decimal_digit_value(ch: char) -> Option<u32> {
    const BASES: &[u32] = &[
        0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
        0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
        0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
        0xFF10, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
        0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x16A60, 0x16AC0,
        0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E950, 0x1FBF0,
    ];
    let cp = ch as u32;
    for &base in BASES {
        if cp >= base && cp < base + 10 {
            return Some(cp - base);
        }
    }
    None
}

/// Python-style `str.isdecimal()` + `int()` for non-negative integers.
pub(crate) fn parse_decimal_i64(text: &str) -> Option<i64> {
    if text.is_empty() {
        return None;
    }
    let mut value: i64 = 0;
    for ch in text.chars() {
        let digit = decimal_digit_value(ch)?;
        value = value.checked_mul(10)?.checked_add(digit as i64)?;
    }
    Some(value)
}

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn build_work_caption(
    work: &crate::models::MergedWork,
    t: TranslateFn<'_>,
    actress_name: Option<&str>,
) -> String {
    let mut caption_parts: Vec<String> = Vec::new();
    if let Some(name) = actress_name.filter(|name| !name.is_empty()) {
        caption_parts.push(escape_html(name));
    }
    let title = take_chars(work.title.trim(), 140);
    if !title.is_empty() {
        caption_parts.push(format!("<b>{}</b>", escape_html(&title)));
        caption_parts.push(String::new());
    }
    caption_parts.extend(work_metadata(work, t));
    if let Some(source_url) = work_source_url(&work.url) {
        caption_parts.push(format!(
            "<a href=\"{}\">{}</a>",
            escape_html_attr(&source_url),
            t("work_open_source", &[])
        ));
    }
    caption_parts.join("\n")
}

/// Send latest-work covers as one media group (2-10 items), falling back to individual photos.
pub async fn send_works_media_group(
    state: &Arc<AppState>,
    chat_id: i64,
    works: &[crate::models::MergedWork],
    t: TranslateFn<'_>,
    actress_by_id: Option<&HashMap<String, String>>,
) -> Vec<Message> {
    let valid: Vec<&crate::models::MergedWork> = works
        .iter()
        .filter(|work| !work.id.is_empty() && !work.img.trim().is_empty())
        .collect();
    if valid.is_empty() {
        return Vec::new();
    }
    if valid.len() == 1 {
        return send_works_individually(state, chat_id, works, t, actress_by_id).await;
    }
    let covers = join_all(valid.iter().map(|work| {
        state
            .cover_cache
            .get_or_download(work.img.trim(), &state.config.proxy_addr)
    }))
    .await;
    let mut items = Vec::with_capacity(valid.len());
    for (work, cover) in valid.iter().zip(covers) {
        let actress_name = actress_by_id.and_then(|map| map.get(&work.id).map(String::as_str));
        let caption = build_work_caption(work, t, actress_name);
        let photo = match cover {
            Some(bytes) => PhotoInput::Bytes(bytes),
            None => PhotoInput::Url(work.img.trim().to_string()),
        };
        items.push(MediaGroupItem {
            photo,
            caption: Some(caption),
            parse_mode: Some("HTML".to_string()),
        });
    }
    match state.telegram.send_media_group(chat_id, &items).await {
        Ok(messages) => messages,
        Err(err) => {
            tracing::warn!("发送作品相册失败，降级为逐条发送: {err}");
            send_works_individually(state, chat_id, works, t, actress_by_id).await
        }
    }
}

async fn send_works_individually(
    state: &Arc<AppState>,
    chat_id: i64,
    works: &[crate::models::MergedWork],
    t: TranslateFn<'_>,
    actress_by_id: Option<&HashMap<String, String>>,
) -> Vec<Message> {
    let valid: Vec<&crate::models::MergedWork> = works
        .iter()
        .filter(|work| !work.id.is_empty() && !work.img.trim().is_empty())
        .collect();
    if valid.is_empty() {
        return Vec::new();
    }
    let covers = join_all(valid.iter().map(|work| {
        state
            .cover_cache
            .get_or_download(work.img.trim(), &state.config.proxy_addr)
    }))
    .await;

    let mut sent_messages = Vec::new();
    for (work, cover) in valid.iter().zip(covers) {
        let av_id = work.id.as_str();
        let img_url = work.img.trim();
        let actress_name = actress_by_id.and_then(|map| map.get(av_id).map(String::as_str));
        let caption = build_work_caption(work, t, actress_name);
        let button = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
            t("search_magnet_for", &[av_id]),
            state.callback.act_callback_data("magnet", av_id),
        )]]);
        let photo = match cover {
            Some(bytes) => PhotoInput::Bytes(bytes),
            None => PhotoInput::Url(img_url.to_string()),
        };
        match state
            .telegram
            .send_photo(chat_id, photo, &caption, Some("HTML"), Some(&button))
            .await
        {
            Ok(sent) => sent_messages.push(sent),
            Err(err) => {
                tracing::warn!("发送作品图片失败: {err}");
                match state
                    .telegram
                    .send_message(chat_id, &caption, Some("HTML"), Some(&button), true)
                    .await
                {
                    Ok(sent) => sent_messages.push(sent),
                    Err(err) => tracing::warn!("发送作品文本回退失败: {err}"),
                }
            }
        }
    }
    sent_messages
}

async fn show_search_failed(
    state: &Arc<AppState>,
    msg: &Message,
    waiting: Option<&Message>,
    lang: &str,
    query: &str,
) {
    let retry_kb = InlineKeyboardMarkup::new(vec![
        vec![InlineKeyboardButton::callback(
            state.service.i18n.t("search_retry", lang),
            state.callback.act_callback_data("search", query),
        )],
        vec![InlineKeyboardButton::callback(
            state.service.i18n.t("nav_menu", lang),
            encode_nav("menu", &[]),
        )],
    ]);
    let text = state.service.i18n.t("search_failed", lang);
    if let Some(waiting) = waiting {
        let _ = state
            .telegram
            .edit_message_text(
                waiting.chat.id,
                waiting.message_id,
                &text,
                None,
                Some(&retry_kb),
                true,
            )
            .await;
    } else {
        let _ = state
            .telegram
            .send_message(msg.chat.id, &text, None, Some(&retry_kb), true)
            .await;
    }
}

pub async fn run_search_reply(
    state: &Arc<AppState>,
    msg: &Message,
    query: &str,
    user_id: Option<i64>,
    q: Option<&CallbackQuery>,
    back_nav: Option<&str>,
    start_new: bool,
) {
    let lang = lang_for_user(state, user_id).await;
    let cancel_token = CancellationToken::new();
    let cancel_data = user_id.map(|uid| state.callback.short_callback("cancel", &uid.to_string()));
    let cancel_kb = cancel_data.as_ref().map(|data| {
        InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
            state.service.i18n.t("search_cancel_btn", &lang),
            data.clone(),
        )]])
    });

    let waiting = match state
        .telegram
        .send_message(
            msg.chat.id,
            &state.service.i18n.t("search_loading", &lang),
            None,
            cancel_kb.as_ref(),
            true,
        )
        .await
    {
        Ok(message) => Some(message),
        Err(err) => {
            tracing::warn!("发送查询等待消息失败: {err}");
            None
        }
    };

    let _guard = if let (Some(uid), Some(data)) = (user_id, cancel_data) {
        PENDING_QUERIES.lock().insert(
            uid,
            PendingCancel {
                token: data.clone(),
                cancel: cancel_token.clone(),
                lang: lang.clone(),
            },
        );
        Some(PendingGuard {
            user_id: uid,
            token: data,
        })
    } else {
        None
    };

    let profile = tokio::select! {
        _ = cancel_token.cancelled() => {
            if let Some(waiting) = &waiting {
                let _ = state
                    .telegram
                    .edit_message_text(
                        waiting.chat.id,
                        waiting.message_id,
                        &state.service.i18n.t("search_cancel_done", &lang),
                        None,
                        None,
                        true,
                    )
                    .await;
            }
            return;
        }
        profile = state.service.query_profile_async(query) => profile,
    };

    if cancel_token.is_cancelled() {
        if let Some(waiting) = &waiting {
            let _ = state
                .telegram
                .edit_message_text(
                    waiting.chat.id,
                    waiting.message_id,
                    &state.service.i18n.t("search_cancel_done", &lang),
                    None,
                    None,
                    true,
                )
                .await;
        }
        return;
    }

    let is_fav = if profile.found {
        if let (Some(uid), Some(star_name)) = (user_id, profile.star_name.as_deref()) {
            state.favorites.is_favorite(uid, star_name).await
        } else {
            false
        }
    } else {
        false
    };

    if let Some(uid) = user_id {
        let _ = state
            .favorites
            .record_favorite_query(uid, &normalize_name(query))
            .await;
    }

    let today = timefmt::now_local_date();
    let trans = make_translator(state, &lang);
    let t: TranslateFn<'_> = &trans;
    let (base_text, keyboard) = format_profile(
        &profile,
        user_id,
        is_fav,
        today,
        back_nav,
        &state.callback,
        t,
    );

    let _ = state.favorites.increment_stat("total_searches", 1).await;
    if profile.found {
        let _ = state
            .favorites
            .increment_stat("total_profiles_viewed", 1)
            .await;
    }

    let avatar_url = if profile.found {
        profile
            .avatar_url
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_string()
    } else {
        String::new()
    };
    let use_photo = !avatar_url.is_empty() && base_text.chars().count() < 950;
    let uid = user_id.unwrap_or(0);
    let q_data = q.and_then(|query| query.data.as_deref()).unwrap_or("");
    let show_result = if use_photo {
        let avatar_bytes = state
            .cover_cache
            .get_or_download(&avatar_url, &state.config.proxy_addr)
            .await;
        let photo = match avatar_bytes {
            Some(bytes) => PhotoInput::Bytes(bytes),
            None => PhotoInput::Url(avatar_url),
        };
        if start_new || q.is_none() {
            state
                .activity
                .send_replace(
                    &state.telegram,
                    msg,
                    uid,
                    SessionForm::Photo,
                    &base_text,
                    Some(&photo),
                    keyboard.as_ref(),
                )
                .await
        } else {
            state
                .activity
                .show_photo(
                    &state.telegram,
                    q_data,
                    msg,
                    uid,
                    &photo,
                    &base_text,
                    keyboard.as_ref(),
                    false,
                )
                .await
        }
    } else if start_new || q.is_none() {
        state
            .activity
            .send_replace(
                &state.telegram,
                msg,
                uid,
                SessionForm::Text,
                &base_text,
                None,
                keyboard.as_ref(),
            )
            .await
    } else {
        state
            .activity
            .show_text(
                &state.telegram,
                q_data,
                msg,
                uid,
                &base_text,
                keyboard.as_ref(),
                false,
            )
            .await
    };

    if let Err(err) = show_result {
        tracing::error!("query failed: {err}");
        show_search_failed(state, msg, waiting.as_ref(), &lang, query).await;
        return;
    }

    if let Some(waiting) = &waiting {
        let _ = state
            .telegram
            .delete_message(waiting.chat.id, waiting.message_id)
            .await;
    }

    if profile.found && state.config.send_latest_covers {
        let works = profile.latest_works.as_deref().unwrap_or(&[]);
        let limit = state.config.latest_cover_limit.max(0) as usize;
        let selected: Vec<_> = works.iter().take(limit).cloned().collect();
        if !selected.is_empty() {
            let sent = send_works_media_group(state, msg.chat.id, &selected, t, None).await;
            if let Some(uid) = user_id {
                for message in sent {
                    state.activity.attach(uid, message.message_id);
                }
            }
        }
    }
}

pub async fn search_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, args: &[String]) {
    let query = args.join(" ");
    let query = query.trim();
    let user_id = update.effective_user().map(|user| user.id);
    if query.is_empty() {
        let lang = lang_for_update(state, update).await;
        let (text, keyboard) = search_prompt(state, &lang);
        if let Err(err) = state
            .activity
            .send_replace(
                &state.telegram,
                msg,
                user_id.unwrap_or(0),
                SessionForm::Text,
                &text,
                None,
                Some(&keyboard),
            )
            .await
        {
            tracing::error!("search prompt failed: {err}");
        }
        return;
    }
    run_search_reply(state, msg, query, user_id, None, None, true).await;
}

pub async fn on_text(state: &Arc<AppState>, update: &Update, msg: &Message) {
    let Some(text) = msg.text.as_deref() else {
        return;
    };
    let query = text.trim();
    if query.is_empty() {
        return;
    }
    let user_id = update.effective_user().map(|user| user.id);
    if let Some(uid) = user_id
        && let Some(number) = parse_decimal_i64(query)
        && crate::handlers::rank::select_rank_number(state, update, msg, uid, number).await
    {
        return;
    }
    if contains_av_code(Some(query)) {
        crate::handlers::magnet::run_magnet_reply(state, msg, query, user_id, None, None, true)
            .await;
        return;
    }
    run_search_reply(state, msg, query, user_id, None, None, true).await;
}

pub async fn search_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
) {
    let parts: Vec<&str> = payload.split('|').collect();
    let query = parts[0];
    let page_str = parts
        .get(1)
        .copied()
        .filter(|part| parts.len() == 2 && parse_decimal_i64(part).is_some());
    let back_nav = page_str.map(|page| encode_nav("hist", &[("page", page)]));
    let _ = state
        .telegram
        .answer_callback_query(&q.id, None, false)
        .await;
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let user_id = update.effective_user().map(|user| user.id);
    run_search_reply(
        state,
        msg,
        query,
        user_id,
        Some(q),
        back_nav.as_deref(),
        false,
    )
    .await;
}

pub async fn cancel_search_callback(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) {
    let data = q.data.as_deref().unwrap_or("");
    let default_lang = state.service.i18n.default_lang().to_string();
    let Some(uid_str) = state.callback.resolve_callback("cancel", data, true) else {
        let text = state.service.i18n.t("fav_expired", &default_lang);
        let _ = state
            .telegram
            .answer_callback_query(&q.id, Some(&text), true)
            .await;
        return;
    };
    let Some(caller_id) = update.effective_user().map(|user| user.id) else {
        return;
    };
    let target_id = uid_str.parse::<i64>().ok();
    if target_id != Some(caller_id) {
        let text = state.service.i18n.t("search_cancel_denied", &default_lang);
        let _ = state
            .telegram
            .answer_callback_query(&q.id, Some(&text), true)
            .await;
        return;
    }
    let pending = PENDING_QUERIES.lock().get(&caller_id).cloned();
    let Some(pending) = pending else {
        let text = state.service.i18n.t("search_none_running", &default_lang);
        let _ = state
            .telegram
            .answer_callback_query(&q.id, Some(&text), false)
            .await;
        return;
    };
    if pending.token != data {
        let text = state.service.i18n.t("search_none_running", &default_lang);
        let _ = state
            .telegram
            .answer_callback_query(&q.id, Some(&text), false)
            .await;
        return;
    }
    PENDING_QUERIES.lock().remove(&caller_id);
    pending.cancel.cancel();
    let text = state.service.i18n.t("search_cancelled", &pending.lang);
    let _ = state
        .telegram
        .answer_callback_query(&q.id, Some(&text), false)
        .await;
}
