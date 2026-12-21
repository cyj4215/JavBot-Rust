use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::ui::{join_blocks, page_header};
use crate::navigation::{decode_nav, encode_nav};
use crate::services::i18n::{I18nService, detect_language};
use crate::telegram::*;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

pub struct CommandSpec {
    pub name: &'static str,
    pub section: &'static str,
    pub labels: [(&'static str, &'static str); 3],
    pub help_key: Option<&'static str>,
    pub show_in_help: bool,
}

const COMMAND_CATALOG: &[CommandSpec] = &[
    CommandSpec {
        name: "start",
        section: "query",
        labels: [
            ("zh_CN", "开始使用"),
            ("en_US", "Start"),
            ("ja_JP", "スタート"),
        ],
        help_key: None,
        show_in_help: false,
    },
    CommandSpec {
        name: "help",
        section: "query",
        labels: [
            ("zh_CN", "查看帮助"),
            ("en_US", "Show help"),
            ("ja_JP", "ヘルプを見る"),
        ],
        help_key: None,
        show_in_help: false,
    },
    CommandSpec {
        name: "language",
        section: "more",
        labels: [
            ("zh_CN", "切换语言"),
            ("en_US", "Change language"),
            ("ja_JP", "言語を切り替え"),
        ],
        help_key: Some("help_language"),
        show_in_help: true,
    },
    CommandSpec {
        name: "s",
        section: "query",
        labels: [
            ("zh_CN", "查询女优信息"),
            ("en_US", "Search an actress"),
            ("ja_JP", "女優を検索"),
        ],
        help_key: Some("help_s"),
        show_in_help: true,
    },
    CommandSpec {
        name: "search",
        section: "query",
        labels: [
            ("zh_CN", "搜索磁力链接"),
            ("en_US", "Search magnets"),
            ("ja_JP", "マグネット検索"),
        ],
        help_key: Some("help_search"),
        show_in_help: true,
    },
    CommandSpec {
        name: "rank",
        section: "discover",
        labels: [
            ("zh_CN", "热门女优排行榜"),
            ("en_US", "Popular actresses"),
            ("ja_JP", "人気ランキング"),
        ],
        help_key: Some("help_rank"),
        show_in_help: true,
    },
    CommandSpec {
        name: "rookie",
        section: "discover",
        labels: [
            ("zh_CN", "近期出道女优"),
            ("en_US", "New debuts"),
            ("ja_JP", "新人女優"),
        ],
        help_key: Some("help_rookie"),
        show_in_help: true,
    },
    CommandSpec {
        name: "history",
        section: "more",
        labels: [
            ("zh_CN", "最近搜索记录"),
            ("en_US", "Recent history"),
            ("ja_JP", "検索履歴"),
        ],
        help_key: Some("help_history"),
        show_in_help: true,
    },
    CommandSpec {
        name: "fav",
        section: "favorites",
        labels: [
            ("zh_CN", "收藏女优"),
            ("en_US", "Add favorite"),
            ("ja_JP", "お気に入り追加"),
        ],
        help_key: Some("help_fav"),
        show_in_help: true,
    },
    CommandSpec {
        name: "unfav",
        section: "favorites",
        labels: [
            ("zh_CN", "取消收藏"),
            ("en_US", "Remove favorite"),
            ("ja_JP", "お気に入り解除"),
        ],
        help_key: Some("help_unfav"),
        show_in_help: true,
    },
    CommandSpec {
        name: "myfav",
        section: "favorites",
        labels: [
            ("zh_CN", "我的收藏"),
            ("en_US", "My favorites"),
            ("ja_JP", "お気に入り一覧"),
        ],
        help_key: Some("help_myfav"),
        show_in_help: true,
    },
    CommandSpec {
        name: "favlatest",
        section: "favorites",
        labels: [
            ("zh_CN", "收藏女优最新作品"),
            ("en_US", "New works of favorites"),
            ("ja_JP", "お気に入りの新作"),
        ],
        help_key: Some("help_favlatest"),
        show_in_help: true,
    },
    CommandSpec {
        name: "exportfav",
        section: "favorites",
        labels: [
            ("zh_CN", "导出收藏为文件"),
            ("en_US", "Export favorites"),
            ("ja_JP", "お気に入り書き出し"),
        ],
        help_key: Some("help_exportfav"),
        show_in_help: true,
    },
    CommandSpec {
        name: "push",
        section: "more",
        labels: [
            ("zh_CN", "新作品推送开关"),
            ("en_US", "New-work push"),
            ("ja_JP", "新作通知"),
        ],
        help_key: Some("help_push"),
        show_in_help: true,
    },
    CommandSpec {
        name: "stats",
        section: "more",
        labels: [
            ("zh_CN", "使用统计"),
            ("en_US", "Usage stats"),
            ("ja_JP", "利用統計"),
        ],
        help_key: Some("help_stats"),
        show_in_help: true,
    },
];

const HELP_SECTIONS: &[(&str, &str)] = &[
    ("help_sec_query", "query"),
    ("help_sec_discover", "discover"),
    ("help_favorites", "favorites"),
    ("help_sec_more", "more"),
];

pub fn label_for(spec: &CommandSpec, locale: &str) -> String {
    spec.labels
        .iter()
        .find(|(code, _)| *code == locale)
        .map(|(_, label)| (*label).to_string())
        .unwrap_or_else(|| spec.labels[0].1.to_string())
}

pub fn commands_for(locale: &str) -> Vec<BotCommand> {
    COMMAND_CATALOG
        .iter()
        .map(|spec| BotCommand {
            command: spec.name.to_string(),
            description: label_for(spec, locale),
        })
        .collect()
}

pub fn startup_message_text(i18n: &I18nService, version: &str, lang: &str) -> String {
    let mut lines = vec![
        format!("{} (v{})", i18n.t("bot_started", lang), version),
        String::new(),
        format!("<b>{}</b>", i18n.t("startup_features", lang)),
    ];
    for spec in COMMAND_CATALOG {
        if let Some(help_key) = spec.help_key {
            lines.push(format!("• {}", i18n.t(help_key, lang)));
        } else {
            lines.push(format!("• /{} - {}", spec.name, label_for(spec, lang)));
        }
    }
    lines.extend([
        String::new(),
        i18n.t("startup_batch_fav_hint", lang),
        i18n.t("startup_batch_fav_example", lang),
        String::new(),
        i18n.t("startup_cta", lang),
    ]);
    lines.join("\n")
}

pub fn t(state: &Arc<AppState>, lang: &str, key: &str) -> String {
    state.service.i18n.t(key, lang)
}

pub fn tf(state: &Arc<AppState>, lang: &str, key: &str, args: &[&str]) -> String {
    state.service.i18n.tf(key, lang, args)
}

pub fn make_translator<'a>(
    state: &'a Arc<AppState>,
    lang: &'a str,
) -> impl Fn(&str, &[&str]) -> String + 'a {
    move |key, args| state.service.i18n.tf(key, lang, args)
}

pub fn is_allowed(update: &Update, allowed: &HashSet<i64>) -> bool {
    if allowed.is_empty() {
        return true;
    }
    update
        .effective_user()
        .map(|u| allowed.contains(&u.id))
        .unwrap_or(false)
}

pub async fn lang_for_user(state: &Arc<AppState>, user_id: Option<i64>) -> String {
    let default = state.service.i18n.default_lang().to_string();
    let Some(user_id) = user_id else {
        return default;
    };
    match state.favorites.get_user_language(user_id).await {
        lang if !lang.is_empty() => lang,
        _ => default,
    }
}

pub async fn lang_for_entity(state: &Arc<AppState>, user: Option<&User>) -> String {
    let default = state.service.i18n.default_lang().to_string();
    let Some(user) = user else { return default };
    if let Some(stored) = state.favorites.peek_user_language(user.id).await
        && !stored.is_empty()
    {
        return stored;
    }
    let detected = detect_language(user.language_code.as_deref(), &default);
    state
        .favorites
        .set_user_language_if_absent(user.id, &detected)
        .await
}

pub async fn lang_for_update(state: &Arc<AppState>, update: &Update) -> String {
    lang_for_entity(state, update.effective_user()).await
}

pub fn menu_text(state: &Arc<AppState>, lang: &str) -> String {
    t(state, lang, "bot_welcome")
}

pub fn menu_keyboard(state: &Arc<AppState>, lang: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "menu_search_actress"),
                encode_nav("search", &[]),
            ),
            InlineKeyboardButton::callback(
                t(state, lang, "menu_magnet"),
                encode_nav("magnet", &[]),
            ),
        ],
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "menu_rank"),
                encode_nav("rank", &[("page", "1")]),
            ),
            InlineKeyboardButton::callback(
                t(state, lang, "menu_rookie"),
                encode_nav("rookie", &[("page", "1")]),
            ),
        ],
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "menu_favorites"),
                encode_nav("favlist", &[("page", "1"), ("sort", "date")]),
            ),
            InlineKeyboardButton::callback(
                t(state, lang, "menu_history"),
                encode_nav("hist", &[("page", "1")]),
            ),
        ],
        vec![
            InlineKeyboardButton::callback(t(state, lang, "menu_help"), encode_nav("help", &[])),
            InlineKeyboardButton::callback(
                t(state, lang, "menu_settings"),
                encode_nav("settings", &[]),
            ),
        ],
    ])
}

pub fn help_text(state: &Arc<AppState>, lang: &str) -> String {
    let mut lines = vec![page_header(&t(state, lang, "help_title"), None)];
    for (section_key, section) in HELP_SECTIONS {
        let specs: Vec<&CommandSpec> = COMMAND_CATALOG
            .iter()
            .filter(|s| s.section == *section && s.show_in_help && s.help_key.is_some())
            .collect();
        if specs.is_empty() {
            continue;
        }
        lines.push(String::new());
        lines.push(format!("<b>{}</b>", t(state, lang, section_key)));
        for spec in specs {
            lines.push(t(state, lang, spec.help_key.unwrap()));
        }
    }
    lines.extend([
        String::new(),
        format!("<i>{}</i>", t(state, lang, "help_free_text")),
        format!("<i>{}</i>", t(state, lang, "help_av_id")),
    ]);
    lines.join("\n")
}

pub fn search_prompt(state: &Arc<AppState>, lang: &str) -> (String, InlineKeyboardMarkup) {
    let text = join_blocks(&[
        page_header(
            &t(state, lang, "menu_search_actress"),
            Some(&t(state, lang, "search_usage")),
        ),
        t(state, lang, "search_actress"),
        format!("<i>{}</i>", t(state, lang, "help_av_id")),
    ]);
    let keyboard = InlineKeyboardMarkup::new(vec![vec![
        InlineKeyboardButton::callback(t(state, lang, "menu_magnet"), encode_nav("magnet", &[])),
        InlineKeyboardButton::callback(t(state, lang, "nav_back_menu"), encode_nav("menu", &[])),
    ]]);
    (text, keyboard)
}

pub fn magnet_prompt(state: &Arc<AppState>, lang: &str) -> (String, InlineKeyboardMarkup) {
    let text = join_blocks(&[
        page_header(
            &t(state, lang, "menu_magnet"),
            Some(&t(state, lang, "magnet_usage")),
        ),
        t(state, lang, "magnet_prompt_hint"),
        format!("<i>{}</i>", t(state, lang, "help_free_text")),
    ]);
    let keyboard = InlineKeyboardMarkup::new(vec![vec![
        InlineKeyboardButton::callback(
            t(state, lang, "menu_search_actress"),
            encode_nav("search", &[]),
        ),
        InlineKeyboardButton::callback(t(state, lang, "nav_back_menu"), encode_nav("menu", &[])),
    ]]);
    (text, keyboard)
}

pub fn help_keyboard(state: &Arc<AppState>, lang: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "menu_search_actress"),
                encode_nav("search", &[]),
            ),
            InlineKeyboardButton::callback(
                t(state, lang, "menu_magnet"),
                encode_nav("magnet", &[]),
            ),
        ],
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "menu_rank"),
                encode_nav("rank", &[("page", "1")]),
            ),
            InlineKeyboardButton::callback(
                t(state, lang, "menu_rookie"),
                encode_nav("rookie", &[("page", "1")]),
            ),
        ],
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "menu_favorites"),
                encode_nav("favlist", &[("page", "1"), ("sort", "date")]),
            ),
            InlineKeyboardButton::callback(
                t(state, lang, "menu_history"),
                encode_nav("hist", &[("page", "1")]),
            ),
        ],
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "menu_settings"),
                encode_nav("settings", &[]),
            ),
            InlineKeyboardButton::callback(
                t(state, lang, "nav_back_menu"),
                encode_nav("menu", &[]),
            ),
        ],
    ])
}

pub fn empty_favorites_markup(state: &Arc<AppState>, lang: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "menu_search_actress"),
                encode_nav("search", &[]),
            ),
            InlineKeyboardButton::callback(
                t(state, lang, "menu_rank"),
                encode_nav("rank", &[("page", "1")]),
            ),
        ],
        vec![InlineKeyboardButton::callback(
            t(state, lang, "nav_menu"),
            encode_nav("menu", &[]),
        )],
    ])
}

pub async fn settings_view(
    state: &Arc<AppState>,
    user_id: i64,
    lang: &str,
) -> (String, InlineKeyboardMarkup) {
    let current_lang = state.favorites.get_user_language(user_id).await;
    let _ = current_lang;
    let settings = state.favorites.get_push_settings(user_id).await;
    let mode = settings.push_mode.as_str();
    let mode_key = match mode {
        "instant" => "push_mode_instant_btn",
        "digest" => "push_mode_digest_btn",
        "off" => "push_mode_off_btn",
        _ => "push_mode_instant_btn",
    };
    let lang_name = state
        .service
        .i18n
        .supported_languages()
        .get(lang)
        .cloned()
        .unwrap_or_else(|| lang.to_string());
    let text = join_blocks(&[
        page_header(&t(state, lang, "settings_title"), None),
        format!(
            "{}\n{}",
            tf(state, lang, "settings_language", &[&lang_name]),
            tf(state, lang, "settings_push", &[&t(state, lang, mode_key)])
        ),
        t(state, lang, "settings_hint"),
    ]);
    let keyboard = InlineKeyboardMarkup::new(vec![
        vec![
            InlineKeyboardButton::callback("中文", "lang:zh_CN"),
            InlineKeyboardButton::callback("English", "lang:en_US"),
            InlineKeyboardButton::callback("日本語", "lang:ja_JP"),
        ],
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "push_mode_instant_btn"),
                "pushmode:instant",
            ),
            InlineKeyboardButton::callback(
                t(state, lang, "push_mode_digest_btn"),
                "pushmode:digest",
            ),
            InlineKeyboardButton::callback(t(state, lang, "push_mode_off_btn"), "pushmode:off"),
        ],
        vec![InlineKeyboardButton::callback(
            t(state, lang, "nav_back_menu"),
            encode_nav("menu", &[]),
        )],
    ]);
    (text, keyboard)
}

pub async fn start(state: &Arc<AppState>, update: &Update, msg: &Message, _args: &[String]) {
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let text = menu_text(state, &lang);
    let kb = menu_keyboard(state, &lang);
    if let Err(e) = state
        .activity
        .send_replace(
            &state.telegram,
            msg,
            user.id,
            SessionForm::Text,
            &text,
            None,
            Some(&kb),
        )
        .await
    {
        tracing::error!("start handler failed: {e}");
    }
}

pub async fn help_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, _args: &[String]) {
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let text = help_text(state, &lang);
    let kb = help_keyboard(state, &lang);
    if let Err(e) = state
        .activity
        .send_replace(
            &state.telegram,
            msg,
            user.id,
            SessionForm::Text,
            &text,
            None,
            Some(&kb),
        )
        .await
    {
        tracing::error!("help handler failed: {e}");
    }
}

pub async fn send_photo_with_fallback(
    state: &Arc<AppState>,
    chat_id: i64,
    img_url: Option<&str>,
    caption: &str,
    reply_markup: Option<&InlineKeyboardMarkup>,
    retry_photo: bool,
) -> Result<Message, TelegramError> {
    let Some(img_url) = img_url.map(str::trim).filter(|s| !s.is_empty()) else {
        return state
            .telegram
            .send_message(chat_id, caption, Some("HTML"), reply_markup, true)
            .await;
    };
    let download = async {
        if retry_photo {
            state
                .cover_cache
                .get_or_download(img_url, &state.config.proxy_addr)
                .await
        } else {
            tokio::time::timeout(
                Duration::from_secs(10),
                state
                    .cover_cache
                    .get_or_download(img_url, &state.config.proxy_addr),
            )
            .await
            .unwrap_or(None)
        }
    };
    let bytes = download.await;
    if !retry_photo && bytes.is_none() {
        return state
            .telegram
            .send_message(chat_id, caption, Some("HTML"), reply_markup, true)
            .await;
    }
    let photo = match bytes {
        Some(b) => PhotoInput::Bytes(b),
        None => PhotoInput::Url(img_url.to_string()),
    };
    match state
        .telegram
        .send_photo(chat_id, photo, caption, Some("HTML"), reply_markup)
        .await
    {
        Ok(msg) => Ok(msg),
        Err(err) => {
            if !retry_photo && !err.is_bad_request() {
                return Err(err);
            }
            tracing::debug!("发送图片失败，回退到文本: {err}");
            state
                .telegram
                .send_message(chat_id, caption, Some("HTML"), reply_markup, true)
                .await
        }
    }
}

const ACT_PREFIXES: &[&str] = &[
    "works",
    "workdetail",
    "subseries",
    "unsubseries",
    "favquery",
    "magnet",
    "search",
    "copymagnet",
    "favnow",
    "rankfav",
    "unfavnow",
    "undofav",
];

pub async fn act_callback(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) {
    let data = q.data.as_deref().unwrap_or("");
    if !data.starts_with("act:") {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    }
    let token = &data[4..];
    let prefix = token.split(':').next().unwrap_or("");
    if !ACT_PREFIXES.contains(&prefix) {
        let lang = lang_for_update(state, update).await;
        let _ = state
            .telegram
            .answer_callback_query(&q.id, Some(&t(state, &lang, "nav_legacy")), true)
            .await;
        return;
    }
    let consume = matches!(prefix, "favnow" | "unfavnow");
    let payload = state.callback.resolve_callback(prefix, token, consume);
    let Some(payload) = payload else {
        let lang = lang_for_update(state, update).await;
        let key = if consume { "act_done" } else { "fav_expired" };
        let _ = state
            .telegram
            .answer_callback_query(&q.id, Some(&t(state, &lang, key)), consume)
            .await;
        return;
    };
    match prefix {
        "works" => crate::handlers::works::works_action(state, update, q, &payload, true).await,
        "workdetail" => {
            crate::handlers::works::workdetail_action(state, update, q, &payload, true).await
        }
        "subseries" => crate::handlers::works::subseries_action(state, update, q, &payload).await,
        "unsubseries" => {
            crate::handlers::works::unsubseries_action(state, update, q, &payload).await
        }
        "favquery" => crate::handlers::favorites::favquery_action(state, update, q, &payload).await,
        "favnow" => crate::handlers::favorites::favnow_action(state, update, q, &payload).await,
        "rankfav" => crate::handlers::rank::rank_favorite_action(state, update, q, &payload).await,
        "unfavnow" => crate::handlers::favorites::unfavnow_action(state, update, q, &payload).await,
        "undofav" => {
            crate::handlers::favorites::undo_favorite_action(state, update, q, &payload).await
        }
        "magnet" => crate::handlers::magnet::magnet_action(state, update, q, &payload).await,
        "copymagnet" => crate::handlers::magnet::copymagnet_action(state, q, &payload).await,
        "search" => crate::handlers::search::search_action(state, update, q, &payload).await,
        _ => {}
    }
}

pub async fn nav_callback(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) {
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let data = q.data.as_deref().unwrap_or("");
    let Some((page, params)) = decode_nav(data) else {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    };
    let Some(user) = update.effective_user() else {
        return;
    };
    if matches!(
        page.as_str(),
        "menu" | "search" | "magnet" | "help" | "settings"
    ) {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
    }
    let lang = lang_for_update(state, update).await;
    match page.as_str() {
        "menu" => {
            let text = menu_text(state, &lang);
            let kb = menu_keyboard(state, &lang);
            let _ = state
                .activity
                .show_text(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
                .await;
        }
        "search" => {
            let (text, kb) = search_prompt(state, &lang);
            let _ = state
                .activity
                .show_text(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
                .await;
        }
        "magnet" => {
            let (text, kb) = magnet_prompt(state, &lang);
            let _ = state
                .activity
                .show_text(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
                .await;
        }
        "help" => {
            let text = help_text(state, &lang);
            let kb = help_keyboard(state, &lang);
            let _ = state
                .activity
                .show_text(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
                .await;
        }
        "settings" => {
            let (text, kb) = settings_view(state, user.id, &lang).await;
            let _ = state
                .activity
                .show_text(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
                .await;
        }
        "favlist" => {
            let page_num = params
                .get("page")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(1);
            let sort = params.get("sort").map(|s| s.as_str()).unwrap_or("date");
            crate::handlers::favorites::favlist_action(state, update, q, page_num, sort).await;
        }
        "rank" | "rookie" => {
            let page_num = match params.get("page").and_then(|v| v.parse::<i64>().ok()) {
                Some(v) => v,
                None => {
                    let _ = state
                        .telegram
                        .answer_callback_query(&q.id, None, false)
                        .await;
                    return;
                }
            };
            let default_limit = if page == "rank" {
                state
                    .config
                    .rank_limit_default
                    .min(crate::formatters::rankings::RANK_PAGE_SIZE as i64)
            } else {
                state.config.rank_limit_default
            };
            let limit = match params.get("limit").and_then(|v| v.parse::<i64>().ok()) {
                Some(v) => v,
                None => default_limit,
            };
            crate::handlers::rank::rank_page_action(state, update, q, page_num, limit, &page).await;
        }
        "hist" => {
            let page_num = params
                .get("page")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(1);
            crate::handlers::history::hist_action(state, update, q, page_num).await;
        }
        _ => {
            let _ = state
                .telegram
                .answer_callback_query(&q.id, None, false)
                .await;
        }
    }
}

pub async fn legacy_callback(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) {
    let lang = lang_for_update(state, update).await;
    let _ = state
        .telegram
        .answer_callback_query(&q.id, Some(&t(state, &lang, "nav_legacy")), true)
        .await;
}

pub fn parse_command(text: &str) -> Option<(String, Vec<String>)> {
    let trimmed = text.trim();
    if !trimmed.starts_with('/') {
        return None;
    }
    let mut parts = trimmed.split_whitespace();
    let head = parts.next()?;
    let name = head
        .trim_start_matches('/')
        .split('@')
        .next()
        .unwrap_or("")
        .to_string();
    let args: Vec<String> = parts.map(|s| s.to_string()).collect();
    Some((name, args))
}

pub async fn dispatch_update(state: Arc<AppState>, update: Update) -> bool {
    if let Some(q) = update.callback_query.as_ref() {
        if !is_allowed(&update, &state.config.allowed_user_ids) {
            let lang = lang_for_update(&state, &update).await;
            let _ = state
                .telegram
                .answer_callback_query(&q.id, Some(&t(&state, &lang, "no_permission_alert")), true)
                .await;
            return true;
        }
        let data = q.data.as_deref().unwrap_or("");
        if data.starts_with("pushmode:") {
            crate::handlers::push::push_mode_callback(&state, &update, q).await;
        } else if data.starts_with("lang:") {
            crate::handlers::settings::language_callback(&state, &update, q).await;
        } else if data.starts_with("cancel:") {
            crate::handlers::search::cancel_search_callback(&state, &update, q).await;
        } else if data.starts_with("act:") {
            act_callback(&state, &update, q).await;
        } else if data.starts_with("nav:") {
            nav_callback(&state, &update, q).await;
        } else if [
            "menu:",
            "myfav:",
            "rank:",
            "hist:",
            "favquery:",
            "favnow:",
            "unfavnow:",
            "works:",
            "search:",
            "magnet:",
            "copymagnet:",
        ]
        .iter()
        .any(|p| data.starts_with(p))
        {
            legacy_callback(&state, &update, q).await;
        } else {
            let _ = state
                .telegram
                .answer_callback_query(&q.id, None, false)
                .await;
        }
        return true;
    }
    let Some(msg) = update.message.as_ref() else {
        return false;
    };
    if !is_allowed(&update, &state.config.allowed_user_ids) {
        let lang = state.service.i18n.default_lang();
        let _ = state
            .telegram
            .send_message(
                msg.chat.id,
                &t(&state, lang, "no_permission"),
                None,
                None,
                true,
            )
            .await;
        return true;
    }
    let Some(text) = msg.text.as_deref() else {
        return false;
    };
    if let Some((command, args)) = parse_command(text) {
        match command.as_str() {
            "start" => start(&state, &update, msg, &args).await,
            "help" => help_cmd(&state, &update, msg, &args).await,
            "language" => {
                crate::handlers::settings::language_cmd(&state, &update, msg, &args).await
            }
            "s" => crate::handlers::search::search_cmd(&state, &update, msg, &args).await,
            "search" | "magnet" | "m" => {
                crate::handlers::magnet::magnet_cmd(&state, &update, msg, &args).await
            }
            "rank" => crate::handlers::rank::rank_cmd(&state, &update, msg, &args).await,
            "rookie" => crate::handlers::rank::rookie_cmd(&state, &update, msg, &args).await,
            "history" => crate::handlers::history::history_cmd(&state, &update, msg, &args).await,
            "stats" => crate::handlers::stats::stats_cmd(&state, &update, msg, &args).await,
            "fav" => crate::handlers::favorites::favorite_cmd(&state, &update, msg, &args).await,
            "unfav" => {
                crate::handlers::favorites::unfavorite_cmd(&state, &update, msg, &args).await
            }
            "exportfav" => {
                crate::handlers::favorites::export_favorites_cmd(&state, &update, msg, &args).await
            }
            "myfav" => {
                crate::handlers::favorites::my_favorites_cmd(&state, &update, msg, &args).await
            }
            "favlatest" => {
                crate::handlers::favorites::favorites_latest_cmd(&state, &update, msg, &args).await
            }
            "push" => crate::handlers::push::push_toggle_cmd(&state, &update, msg, &args).await,
            "admin" => crate::handlers::admin::admin_cmd(&state, &update, msg, &args).await,
            _ => {}
        }
        return true;
    }
    crate::handlers::search::on_text(&state, &update, msg).await;
    true
}
