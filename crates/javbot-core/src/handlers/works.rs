use crate::app::AppState;
use crate::formatters::ui::{TranslateFn, join_blocks, rich_para, rich_title};
use crate::formatters::works::{work_metadata, work_source_url};
use crate::handlers::common::{lang_for_update, make_translator, waiting_reply};
use crate::handlers::search::parse_decimal_i64;
use crate::models::{JavBusWork, MergedWork};
use crate::navigation::encode_nav;
use crate::telegram::{
    CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, PhotoInput, Update,
};
use crate::util::html::escape_html;
use futures_util::future::FutureExt;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

async fn load_profile_works(state: &Arc<AppState>, name: &str) -> (Vec<MergedWork>, bool) {
    let profile = match AssertUnwindSafe(crate::util::perf::stage(
        "data",
        state.service.query_profile_async(name),
    ))
    .catch_unwind()
    .await
    {
        Ok(profile) => profile,
        Err(_) => {
            tracing::warn!("获取作品失败: {name}");
            return (Vec::new(), true);
        }
    };
    if profile.found
        && let Some(works) = profile.latest_works
        && !works.is_empty()
    {
        return (works, false);
    }
    (Vec::new(), false)
}

async fn get_profile_works(state: &Arc<AppState>, name: &str) -> Vec<MergedWork> {
    let (works, _failed) = load_profile_works(state, name).await;
    works
}

fn build_work_detail(work: &JavBusWork, t: TranslateFn<'_>, series_name: Option<&str>) -> String {
    // Title-first: the (Chinese) title leads; the shelf tag is gone.
    let mut parts: Vec<String> = Vec::new();
    let title_cn = work.title_cn.trim();
    let title = work.title.trim();
    if !title_cn.is_empty() {
        parts.push(format!(
            "<b>🎬 {}</b>",
            escape_html(&take_chars(title_cn, 160))
        ));
    }
    if !title.is_empty() && title != title_cn {
        let escaped = escape_html(&take_chars(title, 160));
        if title_cn.is_empty() {
            parts.push(format!("<b>🎬 {escaped}</b>"));
        } else {
            parts.push(escaped);
        }
    }
    let duration = work.duration.trim();
    if !duration.is_empty() {
        parts.push(t("work_length", &[&escape_html(&take_chars(duration, 24))]));
    }
    let score = work.score.trim();
    if !score.is_empty() {
        parts.push(t("work_score", &[&escape_html(&take_chars(score, 24))]));
    }
    if !work.stars.is_empty() {
        let joined = work.stars.join(", ");
        parts.push(t("work_stars", &[&escape_html(&take_chars(&joined, 100))]));
    }
    if !work.tags.is_empty() {
        let joined = work.tags.join(", ");
        parts.push(t("work_tags", &[&escape_html(&take_chars(&joined, 100))]));
    }
    if !parts.is_empty() {
        parts.push(String::new());
    }
    parts.extend(work_metadata(work, t));
    if let Some(series_name) = series_name.map(str::trim).filter(|name| !name.is_empty()) {
        parts.push(t(
            "work_series",
            &[&escape_html(&take_chars(series_name, 80))],
        ));
    }
    parts.join("\n")
}

fn build_works_page(
    state: &Arc<AppState>,
    works: &[MergedWork],
    star_name: &str,
    index: i64,
    t: TranslateFn<'_>,
    back_nav: Option<&str>,
) -> (String, Option<InlineKeyboardMarkup>, Option<String>) {
    if works.is_empty() {
        return (t("works_empty", &[]), None, None);
    }
    let total = works.len();
    let idx = (index.max(0) as usize).min(total - 1);
    let work = &works[idx];
    let av_id = work.id.as_str();
    let img_url = {
        let trimmed = work.img.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    let title = take_chars(work.title.trim(), 140);
    let idx_label = (idx + 1).to_string();
    let total_label = total.to_string();
    let works_page = t("works_page", &[&idx_label, &total_label]);
    let mut caption_parts = vec![
        format!("<b>🎬 {}</b>", escape_html(star_name)),
        format!("<i>{}</i>", works_page),
    ];
    if !title.is_empty() {
        caption_parts.push(String::new());
        caption_parts.push(format!("<b>{}</b>", escape_html(&title)));
    }
    caption_parts.push(String::new());
    caption_parts.extend(work_metadata(work, t));

    let back_nav = back_nav.filter(|value| !value.is_empty());
    let src_suffix = back_nav
        .map(|value| format!("|src={value}"))
        .unwrap_or_default();
    let mut keyboard: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut nav_row: Vec<InlineKeyboardButton> = Vec::new();
    if idx > 0 {
        nav_row.push(InlineKeyboardButton::callback(
            t("rank_prev", &[]),
            state
                .callback
                .act_callback_data("works", &format!("{star_name}|{}{src_suffix}", idx - 1)),
        ));
    }
    if !av_id.is_empty() {
        nav_row.push(InlineKeyboardButton::callback(
            t("work_detail", &[]),
            state.callback.act_callback_data(
                "workdetail",
                &format!("{av_id}|{star_name}|{idx}{src_suffix}"),
            ),
        ));
        // The magnet button is the single primary action on a works page.
        nav_row.push(
            InlineKeyboardButton::callback(
                t("work_magnet_btn", &[]),
                state.callback.act_callback_data("magnet", av_id),
            )
            .with_style("primary"),
        );
    }
    if idx + 1 < total {
        nav_row.push(InlineKeyboardButton::callback(
            t("rank_next", &[]),
            state
                .callback
                .act_callback_data("works", &format!("{star_name}|{}{src_suffix}", idx + 1)),
        ));
    }
    if !nav_row.is_empty() {
        keyboard.push(nav_row);
    }
    if let Some(source_url) = work_source_url(&work.url) {
        keyboard.push(vec![InlineKeyboardButton::url(
            t("work_open_source", &[]),
            source_url,
        )]);
    }
    let back_data = match back_nav {
        Some(back) => format!("{star_name}|src={back}"),
        None => star_name.to_string(),
    };
    keyboard.push(vec![
        InlineKeyboardButton::callback(
            t("nav_back", &[]),
            state.callback.act_callback_data("favquery", &back_data),
        ),
        InlineKeyboardButton::callback(t("nav_menu", &[]), encode_nav("menu", &[])),
    ]);

    let caption = caption_parts.join("\n");
    (caption, Some(InlineKeyboardMarkup::new(keyboard)), img_url)
}

async fn show_work_card(
    state: &Arc<AppState>,
    q: &CallbackQuery,
    user_id: i64,
    caption: &str,
    keyboard: Option<&InlineKeyboardMarkup>,
    img_url: Option<&str>,
    restore_signed_origin: bool,
) {
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let q_data = q.data.as_deref().unwrap_or("");
    let result = if let Some(img_url) = img_url.filter(|value| !value.is_empty()) {
        let img_bytes = crate::util::perf::stage(
            "cover",
            state
                .cover_cache
                .get_or_download(img_url, &state.config.proxy_addr),
        )
        .await;
        let photo = match img_bytes {
            Some(bytes) => PhotoInput::Bytes(bytes),
            None => PhotoInput::Url(img_url.to_string()),
        };
        crate::util::perf::stage(
            "send",
            state.activity.show_photo(
                &state.telegram,
                q_data,
                msg,
                user_id,
                &photo,
                caption,
                keyboard,
                restore_signed_origin,
            ),
        )
        .await
    } else {
        crate::util::perf::stage(
            "send",
            state.activity.show_text(
                &state.telegram,
                q_data,
                msg,
                user_id,
                caption,
                keyboard,
                restore_signed_origin,
            ),
        )
        .await
    };
    if let Err(err) = result {
        tracing::error!("show work card failed: {err}");
    }
}

async fn show_works_empty(
    state: &Arc<AppState>,
    q: &CallbackQuery,
    star_name: &str,
    back_nav: Option<&str>,
    t: TranslateFn<'_>,
    failed: bool,
) {
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let back_nav = back_nav.filter(|value| !value.is_empty());
    let src_suffix = back_nav
        .map(|value| format!("|src={value}"))
        .unwrap_or_default();
    let mut rows: Vec<Vec<InlineKeyboardButton>> = vec![vec![InlineKeyboardButton::callback(
        t("works_retry", &[]),
        state
            .callback
            .act_callback_data("works", &format!("{star_name}|0{src_suffix}")),
    )]];
    let menu_button = InlineKeyboardButton::callback(t("nav_menu", &[]), encode_nav("menu", &[]));
    if !star_name.is_empty() {
        let back_payload = match back_nav {
            Some(back) => format!("{star_name}|src={back}"),
            None => star_name.to_string(),
        };
        rows.push(vec![
            InlineKeyboardButton::callback(
                t("works_back_profile", &[]),
                state.callback.act_callback_data("favquery", &back_payload),
            ),
            menu_button,
        ]);
    } else {
        rows.push(vec![menu_button]);
    }
    let body = if failed {
        t("works_empty_failed", &[])
    } else {
        t("works_empty", &[])
    };
    let text = join_blocks(&[rich_title(&t("tag_works", &[])), rich_para(&body)]);
    let markup = InlineKeyboardMarkup::new(rows);
    if let Err(err) = state
        .telegram
        .send_card(msg.chat.id, &text, Some(&markup))
        .await
    {
        tracing::error!("send works empty state failed: {err}");
    }
}

fn prefetch_neighbor_covers(state: &Arc<AppState>, works: &[MergedWork], index: i64) {
    if index < 0 {
        return;
    }
    let idx = index as usize;
    for neighbor in [idx.wrapping_sub(1), idx + 1] {
        if neighbor < works.len() && neighbor != idx {
            let url = works[neighbor].img.trim().to_string();
            if !url.is_empty() {
                let cache = state.cover_cache.clone();
                let proxy = state.config.proxy_addr.clone();
                tokio::spawn(async move {
                    let _ = cache.get_or_download(&url, &proxy).await;
                });
            }
        }
    }
}

async fn show_works(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    star_name: &str,
    index: i64,
    back_nav: Option<&str>,
    t: TranslateFn<'_>,
    restore_signed_origin: bool,
) {
    // Best-effort typing feedback while the works list is fetched.
    if let Some(msg) = q.message.as_ref() {
        let _ = state.telegram.send_chat_action(msg.chat.id, "typing").await;
    }
    let (works, failed) = load_profile_works(state, star_name).await;
    if works.is_empty() {
        show_works_empty(state, q, star_name, back_nav, t, failed).await;
        return;
    }
    let (caption, keyboard, img_url) =
        build_works_page(state, &works, star_name, index, t, back_nav);
    prefetch_neighbor_covers(state, &works, index);
    let user_id = update.effective_user().map(|user| user.id).unwrap_or(0);
    show_work_card(
        state,
        q,
        user_id,
        &caption,
        keyboard.as_ref(),
        img_url.as_deref(),
        restore_signed_origin,
    )
    .await;
}

async fn show_work_detail(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
    t: TranslateFn<'_>,
    restore_signed_origin: bool,
) {
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let parts: Vec<&str> = payload.split('|').collect();
    let av_id = parts[0];
    let star_name = parts.get(1).copied().unwrap_or("");
    let index = parts
        .get(2)
        .and_then(|part| parse_decimal_i64(part))
        .unwrap_or(0);
    let back_nav = if parts.len() > 3 && parts[3].starts_with("src=") {
        parts[3].strip_prefix("src=")
    } else if parts.len() > 2 && parts[2].starts_with("src=") {
        parts[2].strip_prefix("src=")
    } else {
        None
    };
    let back_nav = back_nav.filter(|value| !value.is_empty());

    let _ = state.telegram.send_chat_action(msg.chat.id, "typing").await;
    let mut work = state.service.get_av_meta(av_id).await;
    if work.title.trim().is_empty() && work.img.trim().is_empty() {
        if let Err(err) = state
            .telegram
            .send_message(msg.chat.id, &t("work_detail_fail", &[]), None, None, true)
            .await
        {
            tracing::error!("发送详情失败提示失败: {err}");
        }
        show_works(
            state,
            update,
            q,
            star_name,
            index,
            back_nav,
            t,
            restore_signed_origin,
        )
        .await;
        return;
    }

    let date_unknown = work.date.trim().is_empty() || work.date.trim() == "未知";
    if !star_name.is_empty() && (date_unknown || work_source_url(&work.url).is_none()) {
        let works = get_profile_works(state, star_name).await;
        let av_id_lower = av_id.to_lowercase();
        if let Some(summary) = works
            .iter()
            .find(|item| item.id.to_lowercase() == av_id_lower)
        {
            if date_unknown {
                work.date = summary.date.clone();
            }
            if work_source_url(&work.url).is_none() {
                work.url = summary.url.clone();
            }
        }
    }

    let series = state.service.get_av_series(av_id).await;
    let caption = build_work_detail(&work, t, series.as_ref().map(|(name, _)| name.as_str()));
    let nav_suffix = back_nav
        .map(|value| format!("|src={value}"))
        .unwrap_or_default();
    let user_id = update.effective_user().map(|user| user.id);
    let mut rows: Vec<Vec<InlineKeyboardButton>> = vec![vec![
        InlineKeyboardButton::callback(
            t("search_magnet_for", &[av_id]),
            state.callback.act_callback_data("magnet", av_id),
        )
        .with_style("primary"),
    ]];
    if let Some(source_url) = work_source_url(&work.url) {
        rows.push(vec![InlineKeyboardButton::url(
            t("work_open_source", &[]),
            source_url,
        )]);
    }
    if let Some((series_name, series_id)) = series
        && let Some(uid) = user_id
    {
        let subscribed = state.favorites.is_series_subscribed(uid, &series_id).await;
        let action = if subscribed {
            "unsubseries"
        } else {
            "subseries"
        };
        let (btn_text, btn_style) = if subscribed {
            (t("series_unsubscribe", &[]), "danger")
        } else {
            (t("series_subscribe", &[]), "success")
        };
        let detail_payload = format!("{av_id}|{star_name}|{index}{nav_suffix}");
        let series_payload = format!("{series_id}|{series_name}|{detail_payload}");
        rows.push(vec![
            InlineKeyboardButton::callback(
                btn_text,
                state.callback.act_callback_data(action, &series_payload),
            )
            .with_style(btn_style),
        ]);
    }
    rows.push(vec![
        InlineKeyboardButton::callback(
            t("work_back_list", &[]),
            state
                .callback
                .act_callback_data("works", &format!("{star_name}|{index}{nav_suffix}")),
        ),
        InlineKeyboardButton::callback(t("nav_menu", &[]), encode_nav("menu", &[])),
    ]);
    let keyboard = InlineKeyboardMarkup::new(rows);
    let img_url = {
        let trimmed = work.img.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    show_work_card(
        state,
        q,
        user_id.unwrap_or(0),
        &caption,
        Some(&keyboard),
        img_url.as_deref(),
        restore_signed_origin,
    )
    .await;
}

pub async fn works_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
    restore_signed_origin: bool,
) {
    let _ = state
        .telegram
        .answer_callback_query(&q.id, None, false)
        .await;
    let lang = lang_for_update(state, update).await;
    let trans = make_translator(state, &lang);
    let t: TranslateFn<'_> = &trans;
    let parts: Vec<&str> = payload.split('|').collect();
    let index = parts
        .get(1)
        .and_then(|part| parse_decimal_i64(part))
        .unwrap_or(0);
    let back_nav = parts
        .iter()
        .skip(1)
        .find_map(|part| part.strip_prefix("src="))
        .filter(|value| !value.is_empty());
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let _waiting = waiting_reply(state, msg, state.service.i18n.t("works_loading", &lang)).await;
    show_works(
        state,
        update,
        q,
        parts[0],
        index,
        back_nav,
        t,
        restore_signed_origin,
    )
    .await;
}

pub async fn workdetail_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
    restore_signed_origin: bool,
) {
    let _ = state
        .telegram
        .answer_callback_query(&q.id, None, false)
        .await;
    let lang = lang_for_update(state, update).await;
    let trans = make_translator(state, &lang);
    let t: TranslateFn<'_> = &trans;
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let _waiting = waiting_reply(state, msg, state.service.i18n.t("work_loading", &lang)).await;
    show_work_detail(state, update, q, payload, t, restore_signed_origin).await;
}

/// Where a series toggle callback should return after updating the subscription.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SeriesToggleTarget {
    List,
    Discover(i64),
    Detail(String),
    Legacy,
}

/// Decode the payload after `series_id|series_name|`:
/// `list` refreshes the subscription hub, `discover:<page>` refreshes the
/// catalog page, and anything else is the work-detail payload (possibly with
/// `|src=...`).
fn parse_series_toggle_target(parts: &[&str]) -> SeriesToggleTarget {
    if parts.is_empty() {
        return SeriesToggleTarget::Legacy;
    }
    let payload = parts.join("|");
    if payload.is_empty() {
        return SeriesToggleTarget::Legacy;
    }
    if payload == "list" {
        return SeriesToggleTarget::List;
    }
    if let Some(raw_page) = payload.strip_prefix("discover:") {
        let page = raw_page.trim().parse::<i64>().unwrap_or(1).max(1);
        return SeriesToggleTarget::Discover(page);
    }
    SeriesToggleTarget::Detail(payload)
}

async fn series_toggle(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
    subscribe: bool,
) {
    let lang = lang_for_update(state, update).await;
    let trans = make_translator(state, &lang);
    let t: TranslateFn<'_> = &trans;
    let Some(msg) = q.message.as_ref() else {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    };
    let parts: Vec<&str> = payload.split('|').collect();
    let series_id = parts.first().copied().unwrap_or("");
    let series_name = parts.get(1).copied().unwrap_or("");
    let target = parse_series_toggle_target(parts.get(2..).unwrap_or(&[]));
    let _waiting = waiting_reply(state, msg, t("action_loading", &[])).await;
    let user_id = update.effective_user().map(|user| user.id);
    let mut ok = false;
    if let Some(uid) = user_id {
        if subscribe {
            ok = state
                .favorites
                .subscribe_series(uid, series_id, series_name)
                .await;
        } else {
            ok = state.favorites.unsubscribe_series(uid, series_id).await;
        }
    }
    if !ok {
        let alert = t("series_op_fail", &[]);
        let _ = state
            .telegram
            .answer_callback_query(&q.id, Some(alert.as_str()), true)
            .await;
        return;
    }
    let toast_key = if subscribe {
        "series_subscribed"
    } else {
        "series_unsubscribed"
    };
    let toast = t(toast_key, &[series_name]);
    match target {
        SeriesToggleTarget::List => {
            let _ = state
                .telegram
                .answer_callback_query(&q.id, Some(toast.as_str()), false)
                .await;
            crate::handlers::series::refresh_series_list(state, update, q).await;
        }
        SeriesToggleTarget::Discover(page) => {
            let _ = state
                .telegram
                .answer_callback_query(&q.id, Some(toast.as_str()), false)
                .await;
            crate::handlers::series::refresh_series_discover(state, update, q, page).await;
        }
        SeriesToggleTarget::Detail(detail_payload) => {
            let _ = state
                .telegram
                .answer_callback_query(&q.id, None, false)
                .await;
            show_work_detail(state, update, q, &detail_payload, t, false).await;
        }
        SeriesToggleTarget::Legacy => {
            let _ = state
                .telegram
                .answer_callback_query(&q.id, None, false)
                .await;
            if let Err(err) = state
                .telegram
                .send_message(msg.chat.id, &toast, None, None, true)
                .await
            {
                tracing::error!("发送系列订阅结果失败: {err}");
            }
        }
    }
}

pub async fn subseries_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
) {
    series_toggle(state, update, q, payload, true).await;
}

pub async fn unsubseries_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
) {
    series_toggle(state, update, q, payload, false).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf(key: &str, args: &[&str]) -> String {
        let template = match key {
            "tag_work" => "作品详情",
            "work_length" => "⏱️ <b>时长</b>  {} 分钟",
            "work_score" => "⭐ <b>评分</b>  {}",
            "work_stars" => "👥 <b>主演</b>  {}",
            "work_tags" => "🏷️ <b>标签</b>  {}",
            "work_series" => "📺 <b>系列</b>  {}",
            "work_code" => "🆔 <b>番号</b>  {}",
            "work_released" => "📅 <b>发售</b>  {}",
            "work_date_unknown" => "未知日期",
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

    #[test]
    fn work_detail_shows_series_name_escaped_and_truncated() {
        let work = JavBusWork {
            id: "SIRO-5795".to_string(),
            title: "Title".to_string(),
            date: "2026-12-22".to_string(),
            ..Default::default()
        };
        let detail = build_work_detail(&work, &tf, Some("A & <B> Series"));
        assert!(
            detail.contains("📺 <b>系列</b>  A &amp; &lt;B&gt; Series"),
            "detail={detail}"
        );
        let long = "系".repeat(120);
        let truncated = build_work_detail(&work, &tf, Some(&long));
        assert!(
            truncated.contains(&format!("📺 <b>系列</b>  {}", "系".repeat(80))),
            "truncated={truncated}"
        );
        assert!(!truncated.contains(&"系".repeat(81)));
        let without = build_work_detail(&work, &tf, None);
        assert!(!without.contains("系列"));
        let blank = build_work_detail(&work, &tf, Some("   "));
        assert!(!blank.contains("系列"));
    }

    #[test]
    fn series_toggle_target_parsing_keeps_list_detail_and_discover() {
        assert_eq!(parse_series_toggle_target(&[]), SeriesToggleTarget::Legacy);
        assert_eq!(
            parse_series_toggle_target(&[""]),
            SeriesToggleTarget::Legacy
        );
        assert_eq!(
            parse_series_toggle_target(&["list"]),
            SeriesToggleTarget::List
        );
        assert_eq!(
            parse_series_toggle_target(&["discover:2"]),
            SeriesToggleTarget::Discover(2)
        );
        assert_eq!(
            parse_series_toggle_target(&["discover:0"]),
            SeriesToggleTarget::Discover(1)
        );
        assert_eq!(
            parse_series_toggle_target(&["discover:oops"]),
            SeriesToggleTarget::Discover(1)
        );
        assert_eq!(
            parse_series_toggle_target(&["SIRO-5795", "Actress", "0", "src=nav:page:hist:page:1"]),
            SeriesToggleTarget::Detail("SIRO-5795|Actress|0|src=nav:page:hist:page:1".to_string())
        );
    }

    #[test]
    fn javdb_prefixed_series_payloads_keep_prefix_and_route_to_list_or_discover() {
        let list_payload = "javdb:rY2v|Series & One|list";
        let parts: Vec<&str> = list_payload.split('|').collect();
        assert_eq!(parts[0], "javdb:rY2v");
        assert_eq!(parts[1], "Series & One");
        assert_eq!(
            parse_series_toggle_target(&parts[2..]),
            SeriesToggleTarget::List
        );

        let discover_payload = "javdb:rY2v|Series & One|discover:2";
        let parts: Vec<&str> = discover_payload.split('|').collect();
        assert_eq!(parts[0], "javdb:rY2v");
        assert_eq!(
            parse_series_toggle_target(&parts[2..]),
            SeriesToggleTarget::Discover(2)
        );
    }
}
