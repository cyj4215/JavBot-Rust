use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::format_magnet_summary;
use crate::formatters::ui::{TranslateFn, rich_para};
use crate::handlers::common::{lang_for_update, lang_for_user, magnet_prompt, make_translator};
use crate::handlers::search::parse_decimal_i64;
use crate::navigation::encode_nav;
use crate::telegram::{CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, Message, Update};
use crate::util::av_code::split_av_query;
use crate::util::html::escape_html;
use std::sync::Arc;
use std::time::Duration;

/// Insert a cache/stale note as its own `<p><i>…</i></p>` block right after the
/// summary card's `<h3>…</h3>` title.
fn insert_note_after_title(html: &str, note: &str) -> String {
    let block = rich_para(&format!("<i>{note}</i>"));
    if let Some(pos) = html.find("</h3>") {
        let cut = pos + "</h3>".len();
        return format!("{}\n\n{}{}", &html[..cut], block, &html[cut..]);
    }
    format!("{}\n\n{html}", block)
}

pub async fn run_magnet_reply(
    state: &Arc<AppState>,
    msg: &Message,
    query: &str,
    user_id: Option<i64>,
    q: Option<&CallbackQuery>,
    back_nav: Option<&str>,
    start_new: bool,
) {
    let lang = lang_for_user(state, user_id).await;
    let trans = make_translator(state, &lang);
    let t: TranslateFn<'_> = &trans;

    // Best-effort typing feedback while the magnet sources are queried.
    let _ = state.telegram.send_chat_action(msg.chat.id, "typing").await;

    let waiting = match state
        .telegram
        .send_message(
            msg.chat.id,
            &state.service.i18n.t("magnet_loading", &lang),
            None,
            None,
            true,
        )
        .await
    {
        Ok(message) => Some(message),
        Err(err) => {
            tracing::warn!("发送磁力等待消息失败: {err}");
            None
        }
    };

    let (code, filters) = split_av_query(Some(query));
    let search_query = code.unwrap_or_else(|| query.to_string());
    let limit = state.config.magnet_limit.max(0) as usize;
    let timeout_secs = state.config.magnet_timeout.max(0) as u64;
    let meta_fut = async {
        match tokio::time::timeout(
            Duration::from_secs(timeout_secs),
            state.service.get_av_meta(&search_query),
        )
        .await
        {
            Ok(meta) => Some(meta),
            Err(err) => {
                tracing::warn!("获取番号信息超时: {err}");
                None
            }
        }
    };
    let lookup_fut = state.service.get_av_magnets_async(&search_query, limit);
    let (av_meta, lookup) = tokio::join!(meta_fut, lookup_fut);

    let _ = state
        .favorites
        .increment_stat("total_magnet_searches", 1)
        .await;

    let mut detail_lines: Vec<String> = Vec::new();
    if let Some(meta) = av_meta.as_ref()
        && !meta.title.is_empty()
    {
        detail_lines.push(format!(
            "<b>{}</b>",
            state.service.i18n.t("magnet_detail_title", &lang)
        ));
        detail_lines.push(format!(
            "<b>{}</b>  <code>{}</code>",
            state.service.i18n.t("magnet_av_id_label", &lang),
            escape_html(&meta.id)
        ));
        detail_lines.push(format!(
            "<b>{}</b>  {}",
            state.service.i18n.t("magnet_title_label", &lang),
            escape_html(&meta.title)
        ));
        let unknown = state.service.i18n.t("work_date_unknown", &lang);
        let date = meta.date.as_str();
        if !date.is_empty() && date != "未知" && date != unknown {
            detail_lines.push(format!(
                "<b>{}</b>  {}",
                state.service.i18n.t("magnet_date_label", &lang),
                escape_html(date)
            ));
        }
        if !meta.stars.is_empty() {
            let joined = meta
                .stars
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join("、");
            detail_lines.push(state.service.i18n.tf(
                "magnet_stars",
                &lang,
                &[&escape_html(&joined)],
            ));
        }
    }

    let items = filters.apply(&lookup.links);
    let empty_key = if lookup.all_failed() {
        "magnet_error"
    } else {
        "magnet_no_result"
    };
    let (mut text, kb) =
        format_magnet_summary(query, &items, &detail_lines, &filters.label(), empty_key, t);
    if lookup.stale {
        text = insert_note_after_title(&text, &state.service.i18n.t("magnet_stale_note", &lang));
    } else if lookup.cached {
        text = insert_note_after_title(&text, &state.service.i18n.t("magnet_cached_note", &lang));
    }

    if let Some(waiting) = &waiting {
        let _ = state
            .telegram
            .delete_message(waiting.chat.id, waiting.message_id)
            .await;
    }

    let mut rows: Vec<Vec<InlineKeyboardButton>> =
        kb.map(|markup| markup.inline_keyboard).unwrap_or_default();
    if lookup.all_failed() || lookup.stale {
        rows.push(vec![InlineKeyboardButton::callback(
            state.service.i18n.t("magnet_retry", &lang),
            state.callback.act_callback_data("magnet", query),
        )]);
    }
    if let Some(meta) = av_meta.as_ref()
        && !meta.url.trim().is_empty()
    {
        rows.push(vec![InlineKeyboardButton::url(
            state.service.i18n.t("magnet_open_javbus", &lang),
            meta.url.clone(),
        )]);
    }
    let menu_button = InlineKeyboardButton::callback(
        state.service.i18n.t("nav_menu", &lang),
        encode_nav("menu", &[]),
    );
    if let Some(back) = back_nav.filter(|value| !value.is_empty()) {
        rows.push(vec![
            InlineKeyboardButton::callback(
                state.service.i18n.t("nav_back", &lang),
                back.to_string(),
            ),
            menu_button,
        ]);
    } else {
        rows.push(vec![menu_button]);
    }
    let keyboard = InlineKeyboardMarkup::new(rows);

    let uid = user_id.unwrap_or(0);
    let q_data = q.and_then(|query| query.data.as_deref()).unwrap_or("");
    let result = if start_new || q.is_none() {
        state
            .activity
            .send_replace(
                &state.telegram,
                msg,
                uid,
                SessionForm::Rich,
                &text,
                None,
                Some(&keyboard),
            )
            .await
    } else {
        state
            .activity
            .show_rich(
                &state.telegram,
                q_data,
                msg,
                uid,
                &text,
                Some(&keyboard),
                false,
            )
            .await
    };
    if let Err(err) = result {
        tracing::error!("magnet reply failed: {err}");
    }
}

/// Standalone magnet commands (`/search`, `/magnet`, `/m`) now return the
/// retired guidance card instead of searching.
pub async fn magnet_guidance_reply(state: &Arc<AppState>, update: &Update, msg: &Message) {
    let user_id = update.effective_user().map(|user| user.id);
    let lang = lang_for_update(state, update).await;
    let (text, keyboard) = magnet_prompt(state, &lang);
    if let Err(err) = state
        .activity
        .send_replace(
            &state.telegram,
            msg,
            user_id.unwrap_or(0),
            SessionForm::Rich,
            &text,
            None,
            Some(&keyboard),
        )
        .await
    {
        tracing::error!("magnet guidance failed: {err}");
    }
}

pub async fn magnet_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, _args: &[String]) {
    magnet_guidance_reply(state, update, msg).await;
}

pub async fn magnet_action(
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
    run_magnet_reply(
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

pub async fn copymagnet_action(state: &Arc<AppState>, q: &CallbackQuery, payload: &str) {
    let _ = state
        .telegram
        .answer_callback_query(&q.id, None, false)
        .await;
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let text = format!("<code>{}</code>", escape_html(payload));
    if let Err(err) = state
        .telegram
        .send_message(msg.chat.id, &text, Some("HTML"), None, true)
        .await
    {
        tracing::error!("copymagnet failed: {err}");
    }
}
