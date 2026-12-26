use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::ui::{TranslateFn, join_blocks, nl2br_paras, rich_para, rich_title};
use crate::handlers::common::{lang_for_update, make_translator, waiting_reply};
use crate::navigation::encode_nav;
use crate::services::sources::SeriesOption;
use crate::telegram::{CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, Message, Update};
use crate::util::html::escape_html;
use std::collections::HashSet;
use std::sync::Arc;

/// How many catalog entries the Discover series card shows per bot page.
const SERIES_DISCOVER_PAGE_SIZE: usize = 6;
/// JavDb's public `/series` directory renders this many entries per source page.
const SERIES_DIRECTORY_SOURCE_PAGE_SIZE: usize = 60;
const SERIES_DISCOVER_MAX_PAGE: i64 = 10_000;

fn clamp_series_page(page: i64) -> i64 {
    page.clamp(1, SERIES_DISCOVER_MAX_PAGE)
}

fn display_name(sub: &crate::db::favorites::SeriesSubscription) -> String {
    let name = sub.series_name.trim();
    if name.is_empty() {
        sub.series_id.clone()
    } else {
        name.to_string()
    }
}

/// A window of catalog entries for one bot page plus whether another page may follow.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct SeriesWindow {
    options: Vec<SeriesOption>,
    has_next: bool,
}

/// Map a bot page (6 entries) onto JavDb's 60-entry source pages.
/// Returns `(source_page, offset_within_source_page)`.
fn series_window_source(page: i64) -> (i64, usize) {
    let page = clamp_series_page(page);
    let flat = (page - 1).saturating_mul(SERIES_DISCOVER_PAGE_SIZE as i64);
    let source_page_size = SERIES_DIRECTORY_SOURCE_PAGE_SIZE as i64;
    (
        flat / source_page_size + 1,
        (flat % source_page_size) as usize,
    )
}

/// Slice one bot page out of a fetched JavDb source page.
fn series_window_slice(options: Vec<SeriesOption>, page: i64) -> SeriesWindow {
    let page = clamp_series_page(page);
    let offset = series_window_source(page).1;
    let source_len = options.len();
    let window: Vec<SeriesOption> = options
        .into_iter()
        .skip(offset)
        .take(SERIES_DISCOVER_PAGE_SIZE)
        .collect();
    let more_in_source = offset + SERIES_DISCOVER_PAGE_SIZE < source_len;
    let full_source_page = source_len == SERIES_DIRECTORY_SOURCE_PAGE_SIZE;
    let has_next = !window.is_empty() && (more_in_source || full_source_page);
    SeriesWindow {
        options: window,
        has_next,
    }
}

async fn load_series_window(state: &Arc<AppState>, page: i64) -> Option<SeriesWindow> {
    let (source_page, _) = series_window_source(page);
    let options = state
        .service
        .get_series_directory_checked(source_page, SERIES_DIRECTORY_SOURCE_PAGE_SIZE)
        .await?;
    Some(series_window_slice(options, page))
}

async fn build_series_list(
    state: &Arc<AppState>,
    user_id: i64,
    lang: &str,
) -> (String, InlineKeyboardMarkup) {
    let trans = make_translator(state, lang);
    let t: TranslateFn<'_> = &trans;
    let subscriptions = state.favorites.get_series_subscriptions(user_id).await;
    let sign = |payload: &str| state.callback.act_callback_data("unsubseries", payload);
    render_series_list(&subscriptions, t, &sign)
}

/// Render the subscriber's own series list. Unsubscribe buttons stay default.
fn render_series_list(
    subscriptions: &[crate::db::favorites::SeriesSubscription],
    t: TranslateFn<'_>,
    sign_unsubscribe: &dyn Fn(&str) -> String,
) -> (String, InlineKeyboardMarkup) {
    let mut blocks = vec![rich_title(&t("series_list_title", &[]))];
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    if subscriptions.is_empty() {
        blocks.push(nl2br_paras(&t("series_list_empty", &[])));
        rows.push(vec![
            InlineKeyboardButton::callback(t("series_discover_btn", &[]), "hub:seriesdiscover:1"),
            InlineKeyboardButton::callback(t("nav_menu", &[]), encode_nav("menu", &[])),
        ]);
    } else {
        blocks.push(rich_para(&format!(
            "<i>{}</i>",
            t("series_count", &[&subscriptions.len().to_string()])
        )));
        let items: String = subscriptions
            .iter()
            .enumerate()
            .map(|(index, sub)| {
                format!(
                    "<p><b>{:02}</b>  {}</p>",
                    index + 1,
                    escape_html(&display_name(sub))
                )
            })
            .collect();
        blocks.push(items);
        blocks.push(rich_para(&t("series_list_hint", &[])));
        for sub in subscriptions {
            let name = display_name(sub);
            let short: String = name.chars().take(32).collect();
            let label = format!("{} · {}", t("series_unsubscribe", &[]), short);
            let payload = format!("{}|{}|list", sub.series_id, sub.series_name);
            rows.push(vec![InlineKeyboardButton::callback(
                label,
                sign_unsubscribe(&payload),
            )]);
        }
        rows.push(vec![
            InlineKeyboardButton::callback(
                t("series_discover_more_btn", &[]),
                "hub:seriesdiscover:1",
            ),
            InlineKeyboardButton::callback(t("nav_menu", &[]), encode_nav("menu", &[])),
        ]);
    }
    (join_blocks(&blocks), InlineKeyboardMarkup::new(rows))
}

/// Render the Discover series card. `window == None` is a fetch failure;
/// `Some(window)` with no options is an empty directory page.
fn render_series_discover(
    window: Option<&SeriesWindow>,
    subscribed: &HashSet<String>,
    page: i64,
    t: TranslateFn<'_>,
    sign_subscribe: &dyn Fn(&str) -> String,
) -> (String, InlineKeyboardMarkup) {
    let page = clamp_series_page(page);
    let mut blocks = vec![
        rich_title(&t("series_discover_title", &[])),
        rich_para(&format!(
            "<i>{}</i>",
            t("series_discover_source", &[&page.to_string()])
        )),
    ];
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    match window {
        None => {
            blocks.push(rich_para(&t("series_discover_error", &[])));
            rows.push(vec![
                InlineKeyboardButton::callback(t("series_manage_btn", &[]), "hub:series"),
                InlineKeyboardButton::callback(t("nav_menu", &[]), encode_nav("menu", &[])),
            ]);
        }
        Some(window) => {
            if window.options.is_empty() {
                blocks.push(rich_para(&t("series_discover_empty", &[])));
            } else {
                blocks.push(rich_para(&t("series_discover_hint", &[])));
                let items: String = window
                    .options
                    .iter()
                    .enumerate()
                    .map(|(index, option)| {
                        let name = escape_html(option.name.trim());
                        let works_count = option.works_count.to_string();
                        let mut meta = t("series_works_count", &[&works_count]);
                        if subscribed.contains(&option.id) {
                            meta.push_str(&format!(" · {}", t("series_subscribed_mark", &[])));
                        }
                        format!(
                            "<p><b>{:02}</b>  {name}<br><i>{}</i></p>",
                            index + 1,
                            escape_html(&meta)
                        )
                    })
                    .collect();
                blocks.push(items);
                for option in &window.options {
                    if subscribed.contains(&option.id) {
                        continue;
                    }
                    let short: String = option.name.trim().chars().take(32).collect();
                    let label = format!("{} · {}", t("series_subscribe", &[]), short);
                    let payload = format!(
                        "javdb:{}|{}|discover:{}",
                        option.id,
                        option.name.trim(),
                        page
                    );
                    rows.push(vec![InlineKeyboardButton::callback(
                        label,
                        sign_subscribe(&payload),
                    )]);
                }
            }
            let mut nav_row: Vec<InlineKeyboardButton> = Vec::new();
            if page > 1 {
                nav_row.push(InlineKeyboardButton::callback(
                    t("rank_prev", &[]),
                    format!("hub:seriesdiscover:{}", page - 1),
                ));
            }
            if window.has_next {
                nav_row.push(InlineKeyboardButton::callback(
                    t("rank_next", &[]),
                    format!("hub:seriesdiscover:{}", page + 1),
                ));
            }
            if !nav_row.is_empty() {
                rows.push(nav_row);
            }
            rows.push(vec![
                InlineKeyboardButton::callback(t("series_manage_btn", &[]), "hub:series"),
                InlineKeyboardButton::callback(t("nav_menu", &[]), encode_nav("menu", &[])),
            ]);
        }
    }
    (join_blocks(&blocks), InlineKeyboardMarkup::new(rows))
}

/// Stored discovery subscriptions carry a `javdb:` prefix; the catalog uses
/// raw JavDb ids, so normalize before matching marks and offering buttons.
fn javdb_subscribed_ids(
    subscriptions: Vec<crate::db::favorites::SeriesSubscription>,
) -> HashSet<String> {
    subscriptions
        .into_iter()
        .filter_map(|subscription| {
            subscription
                .series_id
                .trim()
                .strip_prefix("javdb:")
                .map(str::to_string)
        })
        .collect()
}

async fn build_series_discover(
    state: &Arc<AppState>,
    user_id: i64,
    lang: &str,
    page: i64,
) -> (String, InlineKeyboardMarkup) {
    let page = clamp_series_page(page);
    let trans = make_translator(state, lang);
    let t: TranslateFn<'_> = &trans;
    let window = load_series_window(state, page).await;
    let subscribed = javdb_subscribed_ids(state.favorites.get_series_subscriptions(user_id).await);
    let sign = |payload: &str| state.callback.act_callback_data("subseries", payload);
    render_series_discover(window.as_ref(), &subscribed, page, t, &sign)
}

pub async fn series_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, _args: &[String]) {
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let (text, keyboard) = build_series_list(state, user.id, &lang).await;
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
        tracing::error!("series list failed: {err}");
    }
}

pub async fn refresh_series_list(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) {
    let Some(user) = update.effective_user() else {
        return;
    };
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let (text, keyboard) = build_series_list(state, user.id, &lang).await;
    let q_data = q.data.as_deref().unwrap_or("");
    let _ = state
        .activity
        .show_rich(
            &state.telegram,
            q_data,
            msg,
            user.id,
            &text,
            Some(&keyboard),
            true,
        )
        .await;
}

/// Best-effort `typing` chat action before a slow network fetch.
async fn typing_action(state: &Arc<AppState>, chat_id: i64) {
    if let Err(err) = state.telegram.send_chat_action(chat_id, "typing").await {
        tracing::debug!("sendChatAction typing failed: {err}");
    }
}

/// Hub page for the public JavDb series catalog (`hub:seriesdiscover:<page>`).
pub async fn series_discover_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, page: i64) {
    let Some(user) = update.effective_user() else {
        return;
    };
    let page = clamp_series_page(page);
    let lang = lang_for_update(state, update).await;
    let trans = make_translator(state, &lang);
    let t: TranslateFn<'_> = &trans;
    let waiting = waiting_reply(state, msg, t("series_discover_loading", &[])).await;
    typing_action(state, msg.chat.id).await;
    let (text, keyboard) = build_series_discover(state, user.id, &lang, page).await;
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
        tracing::error!("series discover failed: {err}");
    }
    drop(waiting);
}

/// Refresh the Discover series card in place after subscribe/unsubscribe.
pub async fn refresh_series_discover(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    page: i64,
) {
    let Some(user) = update.effective_user() else {
        return;
    };
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let page = clamp_series_page(page);
    let lang = lang_for_update(state, update).await;
    typing_action(state, msg.chat.id).await;
    let (text, keyboard) = build_series_discover(state, user.id, &lang, page).await;
    let q_data = q.data.as_deref().unwrap_or("");
    let _ = state
        .activity
        .show_rich(
            &state.telegram,
            q_data,
            msg,
            user.id,
            &text,
            Some(&keyboard),
            true,
        )
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf(key: &str, args: &[&str]) -> String {
        let template = match key {
            "tag_series" => "系列订阅",
            "series_list_title" => "系列订阅",
            "series_count" => "{} 个订阅",
            "series_list_empty" => "还没有订阅",
            "series_list_hint" => "点按下方按钮取消订阅：",
            "series_unsubscribe" => "取消订阅",
            "series_discover_btn" => "发现可订阅系列",
            "series_discover_more_btn" => "发现更多系列",
            "series_manage_btn" => "我的订阅",
            "series_discover_title" => "发现系列",
            "series_discover_source" => "来源：第 {} 页",
            "series_discover_hint" => "不登录，点按订阅",
            "series_discover_error" => "暂时无法获取",
            "series_discover_empty" => "目录是空的",
            "series_works_count" => "{} 部作品",
            "series_subscribed_mark" => "已订阅",
            "series_subscribe" => "订阅系列",
            "rank_prev" => "上一页",
            "rank_next" => "下一页",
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

    fn option(id: &str, name: &str, works_count: i64) -> SeriesOption {
        SeriesOption {
            id: id.to_string(),
            name: name.to_string(),
            works_count,
        }
    }

    fn callbacks(kb: &InlineKeyboardMarkup) -> Vec<&str> {
        kb.inline_keyboard
            .iter()
            .flatten()
            .filter_map(|button| button.callback_data.as_deref())
            .collect()
    }

    #[test]
    fn series_window_maps_six_per_bot_page_onto_sixty_item_source_pages() {
        let source: Vec<SeriesOption> = (0..60)
            .map(|index| option(&format!("id{index}"), &format!("Series {index}"), index))
            .collect();
        let first = series_window_slice(source.clone(), 1);
        assert_eq!(first.options.len(), 6);
        assert_eq!(first.options[0].id, "id0");
        assert_eq!(first.options[5].id, "id5");
        assert!(first.has_next);
        assert_eq!(series_window_source(10), (1, 54));
        assert_eq!(series_window_source(11), (2, 0));
        let last_of_source = series_window_slice(source, 10);
        assert_eq!(last_of_source.options.len(), 6);
        assert_eq!(last_of_source.options[0].id, "id54");
        assert_eq!(last_of_source.options[5].id, "id59");
        assert!(last_of_source.has_next);
    }

    #[test]
    fn series_window_handles_partial_pages_and_ends() {
        let partial: Vec<SeriesOption> = (0..10)
            .map(|index| option(&format!("id{index}"), &format!("Series {index}"), index))
            .collect();
        let first = series_window_slice(partial.clone(), 1);
        assert_eq!(first.options.len(), 6);
        assert!(first.has_next);
        let second = series_window_slice(partial, 2);
        assert_eq!(second.options.len(), 4);
        assert_eq!(second.options[0].id, "id6");
        assert!(!second.has_next);
        let empty = series_window_slice(Vec::new(), 3);
        assert!(empty.options.is_empty());
        assert!(!empty.has_next);
    }

    #[test]
    fn render_series_discover_marks_subscribed_and_builds_buttons() {
        let window = SeriesWindow {
            options: vec![
                option("rY2v", "Series & One", 1172),
                option("9xwV", "Series Two", 12),
            ],
            has_next: true,
        };
        let mut subscribed = HashSet::new();
        subscribed.insert("rY2v".to_string());
        let sign = |payload: &str| format!("signed:{payload}");
        let (text, keyboard) = render_series_discover(Some(&window), &subscribed, 1, &tf, &sign);
        assert!(text.starts_with("<h3>发现系列</h3>"), "text={text}");
        assert!(
            !text.contains("〔") && !text.contains("<code>"),
            "no shelf tag: {text}"
        );
        assert!(text.contains("<p><i>来源：第 1 页</i></p>"), "text={text}");
        assert!(text.contains("<p>不登录，点按订阅</p>"), "text={text}");
        assert!(
            text.contains("<p><b>01</b>  Series &amp; One<br><i>1172 部作品 · 已订阅</i></p>"),
            "text={text}"
        );
        assert!(
            text.contains("<p><b>02</b>  Series Two<br><i>12 部作品</i></p>"),
            "text={text}"
        );
        let buttons = callbacks(&keyboard);
        assert_eq!(
            buttons,
            vec![
                "signed:javdb:9xwV|Series Two|discover:1",
                "hub:seriesdiscover:2",
                "hub:series",
                "nav:page:menu",
            ]
        );
        let labels: Vec<&str> = keyboard
            .inline_keyboard
            .iter()
            .flatten()
            .filter_map(|button| {
                button
                    .callback_data
                    .as_deref()
                    .map(|_| button.text.as_str())
            })
            .collect();
        assert_eq!(labels[0], "订阅系列 · Series Two");
        assert!(
            keyboard
                .inline_keyboard
                .iter()
                .flatten()
                .all(|button| button.style.is_none() && button.disabled.is_none()),
            "series discover buttons must stay default style"
        );
    }

    #[test]
    fn subscribed_marks_normalize_javdb_prefixed_subscription_ids() {
        let subscriptions = vec![
            crate::db::favorites::SeriesSubscription {
                user_id: 1001,
                series_id: "javdb:rY2v".to_string(),
                series_name: "Series & One".to_string(),
            },
            crate::db::favorites::SeriesSubscription {
                user_id: 1001,
                series_id: "S1".to_string(),
                series_name: "Legacy JavBus Series".to_string(),
            },
        ];
        let subscribed = javdb_subscribed_ids(subscriptions);
        assert_eq!(
            subscribed,
            HashSet::from(["rY2v".to_string()]),
            "only javdb-prefixed subscriptions match JavDb catalog ids"
        );
        let window = SeriesWindow {
            options: vec![
                option("rY2v", "Series & One", 1172),
                option("9xwV", "Series Two", 12),
            ],
            has_next: false,
        };
        let sign = |payload: &str| format!("signed:{payload}");
        let (text, keyboard) = render_series_discover(Some(&window), &subscribed, 1, &tf, &sign);
        assert!(text.contains("<i>1172 部作品 · 已订阅</i>"), "text={text}");
        assert!(text.contains("<i>12 部作品</i>"), "text={text}");
        assert!(!text.contains("12 部作品 · 已订阅"), "text={text}");
        let buttons = callbacks(&keyboard);
        assert_eq!(
            buttons,
            vec![
                "signed:javdb:9xwV|Series Two|discover:1",
                "hub:series",
                "nav:page:menu",
            ]
        );
        assert!(!buttons.iter().any(|callback| callback.contains("rY2v")));
    }

    #[test]
    fn render_series_discover_error_and_empty_states() {
        let subscribed = HashSet::new();
        let sign = |payload: &str| format!("signed:{payload}");
        let (text, keyboard) = render_series_discover(None, &subscribed, 2, &tf, &sign);
        assert!(text.contains("<p>暂时无法获取</p>"), "text={text}");
        assert!(text.contains("<p><i>来源：第 2 页</i></p>"), "text={text}");
        assert_eq!(callbacks(&keyboard), vec!["hub:series", "nav:page:menu"]);

        let empty = SeriesWindow {
            options: Vec::new(),
            has_next: false,
        };
        let (text, keyboard) = render_series_discover(Some(&empty), &subscribed, 2, &tf, &sign);
        assert!(text.contains("<p>目录是空的</p>"), "text={text}");
        assert_eq!(
            callbacks(&keyboard),
            vec!["hub:seriesdiscover:1", "hub:series", "nav:page:menu",]
        );
    }

    #[test]
    fn render_series_list_uses_v3_blocks_and_default_buttons() {
        let subscriptions = vec![
            crate::db::favorites::SeriesSubscription {
                user_id: 7,
                series_id: "S1".to_string(),
                series_name: "Series <One> & Co".to_string(),
            },
            crate::db::favorites::SeriesSubscription {
                user_id: 7,
                series_id: "S2".to_string(),
                series_name: "Series Two".to_string(),
            },
        ];
        let sign = |payload: &str| format!("signed:{payload}");
        let (text, keyboard) = render_series_list(&subscriptions, &tf, &sign);
        assert!(text.starts_with("<h3>系列订阅</h3>"), "text={text}");
        assert!(!text.contains("〔"), "text={text}");
        assert!(text.contains("<p><i>2 个订阅</i></p>"), "text={text}");
        assert!(
            text.contains("<p><b>01</b>  Series &lt;One&gt; &amp; Co</p>"),
            "text={text}"
        );
        assert!(text.contains("<p><b>02</b>  Series Two</p>"), "text={text}");
        assert!(
            text.contains("<p>点按下方按钮取消订阅：</p>"),
            "text={text}"
        );
        assert_eq!(
            callbacks(&keyboard),
            vec![
                "signed:S1|Series <One> & Co|list",
                "signed:S2|Series Two|list",
                "hub:seriesdiscover:1",
                "nav:page:menu",
            ]
        );
        assert!(
            keyboard
                .inline_keyboard
                .iter()
                .flatten()
                .all(|b| b.style.is_none() && b.disabled.is_none()),
            "series list buttons stay default"
        );

        let (empty_text, empty_kb) = render_series_list(&[], &tf, &sign);
        assert!(
            empty_text.starts_with("<h3>系列订阅</h3>"),
            "text={empty_text}"
        );
        assert!(
            empty_text.contains("<p>还没有订阅</p>"),
            "text={empty_text}"
        );
        assert!(!empty_text.contains("〔"), "text={empty_text}");
        assert_eq!(
            callbacks(&empty_kb),
            vec!["hub:seriesdiscover:1", "nav:page:menu"]
        );
    }
}
