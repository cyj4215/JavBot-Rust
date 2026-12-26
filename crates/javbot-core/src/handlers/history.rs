use crate::activity::SessionForm;
use crate::app::AppState;
use crate::db::favorites::QueryRecord;
use crate::formatters::looks_like_av_id;
use crate::formatters::ui::{
    TranslateFn, join_blocks, nl2br_paras, rich_footer, rich_para, rich_title,
};
use crate::handlers::common::{lang_for_update, make_translator};
use crate::handlers::search::parse_decimal_i64;
use crate::navigation::encode_nav;
use crate::telegram::{CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, Message, Update};
use crate::util::html::escape_html;
use crate::util::timefmt;
use std::sync::Arc;

const HISTORY_PER_PAGE: i64 = 10;
const MAX_HISTORY: i64 = 50;

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn parse_history_arg(arg: &str) -> i64 {
    let digits = arg.strip_prefix('-').unwrap_or(arg);
    if digits.is_empty() || parse_decimal_i64(digits).is_none() {
        return 1;
    }
    if arg.starts_with('-') {
        return 1;
    }
    parse_decimal_i64(arg).unwrap_or(1).max(1)
}

/// History lists actress queries only; legacy AV-ID rows stay in the database
/// but are no longer shown now that standalone magnet search is retired.
async fn load_history(state: &Arc<AppState>, user_id: i64) -> Vec<QueryRecord> {
    state
        .favorites
        .get_recent_favorite_queries(user_id, MAX_HISTORY)
        .await
        .into_iter()
        .filter(|query| !looks_like_av_id(&query.actress_name))
        .collect()
}

fn render_history_page(
    state: &Arc<AppState>,
    queries: &[QueryRecord],
    page: i64,
    total: i64,
    t: TranslateFn<'_>,
) -> (String, InlineKeyboardMarkup) {
    let total_pages = ((total + HISTORY_PER_PAGE - 1) / HISTORY_PER_PAGE).max(1);
    let page = page.max(1).min(total_pages);
    let start = (page - 1) * HISTORY_PER_PAGE;
    let start_idx = start.max(0) as usize;
    let page_queries: Vec<&QueryRecord> = queries
        .iter()
        .skip(start_idx)
        .take(HISTORY_PER_PAGE as usize)
        .collect();

    let total_text = t("history_total", &[&total.to_string()]);
    let mut blocks = vec![
        rich_title(&t("history_title", &[])),
        rich_para(&format!("<i>{}</i>", total_text)),
    ];
    let mut items = Vec::with_capacity(page_queries.len());
    for (offset, query) in page_queries.iter().enumerate() {
        let idx = start + offset as i64 + 1;
        let name = escape_html(&query.actress_name);
        let time_str = timefmt::fmt_datetime(Some(query.query_time.as_str()));
        items.push(format!(
            "<p><b>{idx:02}</b>  <b>{name}</b>  <i>{time_str}</i></p>"
        ));
    }
    if !items.is_empty() {
        blocks.push(items.join(""));
    }

    let mut footer_parts: Vec<String> = Vec::new();
    if total_pages > 1 {
        footer_parts.push(t(
            "fav_page_info",
            &[&page.to_string(), &total_pages.to_string()],
        ));
    }
    footer_parts.push(t("history_hint", &[]));
    blocks.push(rich_footer(&footer_parts.join("<br>")));

    let mut keyboard: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    for query in &page_queries {
        let name = &query.actress_name;
        // Reserve the "🔍 " prefix outside the 14-character truncation limit
        // so the button stays compact and the search affordance is visible.
        let short = if name.chars().count() > 14 {
            format!("{}…", take_chars(name, 14))
        } else {
            name.clone()
        };
        let btn_label = format!("🔍 {short}");
        let data = format!("{name}|{page}");
        keyboard.push(vec![InlineKeyboardButton::callback(
            btn_label,
            state.callback.act_callback_data("search", &data),
        )]);
    }

    let mut nav_row: Vec<InlineKeyboardButton> = Vec::new();
    if page > 1 {
        nav_row.push(InlineKeyboardButton::callback(
            t("nav_prev", &[]),
            encode_nav("hist", &[("page", &(page - 1).to_string())]),
        ));
    }
    if page < total_pages {
        nav_row.push(InlineKeyboardButton::callback(
            t("nav_next", &[]),
            encode_nav("hist", &[("page", &(page + 1).to_string())]),
        ));
    }
    if !nav_row.is_empty() {
        keyboard.push(nav_row);
    }
    keyboard.push(vec![InlineKeyboardButton::callback(
        t("nav_menu", &[]),
        encode_nav("menu", &[]),
    )]);

    (join_blocks(&blocks), InlineKeyboardMarkup::new(keyboard))
}

fn empty_history_view(
    state: &Arc<AppState>,
    lang: &str,
    t: TranslateFn<'_>,
) -> (String, InlineKeyboardMarkup) {
    let text = join_blocks(&[
        rich_title(&state.service.i18n.t("history_title", lang)),
        nl2br_paras(&state.service.i18n.t("history_empty", lang)),
    ]);
    let keyboard = InlineKeyboardMarkup::new(vec![vec![
        InlineKeyboardButton::callback(t("menu_search_actress", &[]), encode_nav("search", &[])),
        InlineKeyboardButton::callback(t("nav_menu", &[]), encode_nav("menu", &[])),
    ]]);
    (text, keyboard)
}

pub async fn history_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, args: &[String]) {
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let trans = make_translator(state, &lang);
    let t: TranslateFn<'_> = &trans;
    let page = args.first().map(|arg| parse_history_arg(arg)).unwrap_or(1);
    let queries = load_history(state, user.id).await;
    let (text, keyboard) = if queries.is_empty() {
        empty_history_view(state, &lang, t)
    } else {
        render_history_page(state, &queries, page, queries.len() as i64, t)
    };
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
        tracing::error!("history command failed: {err}");
    }
}

pub async fn hist_action(state: &Arc<AppState>, update: &Update, q: &CallbackQuery, page: i64) {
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
    let queries = load_history(state, user.id).await;
    let (text, keyboard) = if queries.is_empty() {
        empty_history_view(state, &lang, t)
    } else {
        render_history_page(state, &queries, page, queries.len() as i64, t)
    };
    let q_data = q.data.as_deref().unwrap_or("");
    if let Err(err) = state
        .activity
        .show_rich(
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
        tracing::error!("history action failed: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn state_with_queries(dir: &tempfile::TempDir) -> Arc<AppState> {
        let cfg = crate::config::BotConfig::test_default(
            dir.path().join("h.db").to_string_lossy().into_owned(),
        );
        let state = crate::app::AppState::new_for_test(cfg).await.unwrap();
        state.favorites.sync_user(7, None, None, None).await;
        assert!(state.favorites.record_favorite_query(7, "三上悠亚").await);
        assert!(
            state
                .favorites
                .record_favorite_query(7, "一二三四五六七八九十一二三四五六七八九十")
                .await
        );
        state
    }

    #[tokio::test]
    async fn history_buttons_prefix_search_emoji_outside_truncation() {
        let dir = tempfile::TempDir::new().unwrap();
        let state = state_with_queries(&dir).await;
        let trans = make_translator(&state, "zh_CN");
        let t: TranslateFn<'_> = &trans;
        let queries = load_history(&state, 7).await;
        assert_eq!(queries.len(), 2);
        let (text, keyboard) = render_history_page(&state, &queries, 1, queries.len() as i64, t);
        assert!(text.starts_with("<h3>🕘 最近搜索</h3>"), "{text}");
        assert!(text.contains("<p><i>📊 共 2 条记录</i></p>"), "{text}");
        assert!(
            text.contains("<footer>💡 <i>点按下方关键词重新查询</i></footer>"),
            "{text}"
        );
        // Buttons: 三上悠亚 and truncated 14-char name, both prefixed with 🔍.
        let labels: Vec<String> = keyboard
            .inline_keyboard
            .iter()
            .flatten()
            .filter(|b| {
                b.callback_data
                    .as_deref()
                    .is_some_and(|d| d.starts_with("act:search:"))
            })
            .map(|b| b.text.clone())
            .collect();
        assert_eq!(labels.len(), 2, "{labels:?}");
        assert!(
            labels.iter().all(|label| label.starts_with("🔍 ")),
            "{labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|label| label == "🔍 一二三四五六七八九十一二三四…"),
            "{labels:?}"
        );
        let long_label = labels
            .iter()
            .find(|label| label.contains('…'))
            .expect("long name label");
        assert_eq!(
            long_label.chars().count(),
            17,
            "🔍 + 14 chars + …: {long_label}"
        );
        let callbacks: Vec<&str> = keyboard
            .inline_keyboard
            .iter()
            .flatten()
            .filter_map(|b| b.callback_data.as_deref())
            .collect();
        assert!(
            callbacks.iter().any(|data| data.starts_with("act:search:")),
            "{callbacks:?}"
        );
        assert!(callbacks.contains(&"nav:page:menu"), "{callbacks:?}");
    }

    #[tokio::test]
    async fn history_empty_card_keeps_emoji_and_empty_keyboard() {
        let dir = tempfile::TempDir::new().unwrap();
        let cfg = crate::config::BotConfig::test_default(
            dir.path().join("h2.db").to_string_lossy().into_owned(),
        );
        let state = crate::app::AppState::new_for_test(cfg).await.unwrap();
        let trans = make_translator(&state, "zh_CN");
        let t: TranslateFn<'_> = &trans;
        let (text, keyboard) = empty_history_view(&state, "zh_CN", t);
        assert!(text.starts_with("<h3>🕘 最近搜索</h3>"), "{text}");
        assert!(
            text.contains("<p>🕘 暂无搜索历史。</p><p>💡 使用 /s 查询女优"),
            "{text}"
        );
        assert_eq!(keyboard.inline_keyboard[0][0].text, "🔍 搜索女优");
    }
}
