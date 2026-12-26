use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::ui::{
    join_blocks, nl2br_paras, rich_details, rich_footer, rich_para, rich_title,
};
use crate::navigation::{decode_nav, encode_nav};
use crate::services::i18n::{I18nService, detect_language};
use crate::telegram::*;
use parking_lot::Mutex;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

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
        name: "series",
        section: "favorites",
        labels: [
            ("zh_CN", "系列订阅"),
            ("en_US", "Series subscriptions"),
            ("ja_JP", "シリーズ購読"),
        ],
        help_key: Some("help_series"),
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
    join_blocks(&[
        rich_title(&t(state, lang, "tag_main")),
        rich_para(&t(state, lang, "bot_welcome")),
    ])
}

pub fn menu_keyboard(state: &Arc<AppState>, lang: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "menu_search_actress"),
                encode_nav("search", &[]),
            )
            .with_style("primary"),
            InlineKeyboardButton::callback(t(state, lang, "menu_discover"), "hub:discover"),
        ],
        vec![
            InlineKeyboardButton::callback(t(state, lang, "menu_collection"), "hub:collection"),
            InlineKeyboardButton::callback(
                t(state, lang, "menu_settings"),
                encode_nav("settings", &[]),
            ),
        ],
    ])
}

pub fn discover_view(state: &Arc<AppState>, lang: &str) -> (String, InlineKeyboardMarkup) {
    let text = join_blocks(&[
        rich_title(&t(state, lang, "menu_discover")),
        rich_para(&format!("<i>{}</i>", t(state, lang, "discover_hint"))),
    ]);
    let keyboard = InlineKeyboardMarkup::new(vec![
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
        vec![InlineKeyboardButton::callback(
            t(state, lang, "nav_menu"),
            encode_nav("menu", &[]),
        )],
    ]);
    (text, keyboard)
}

pub fn collection_view(state: &Arc<AppState>, lang: &str) -> (String, InlineKeyboardMarkup) {
    let text = join_blocks(&[
        rich_title(&t(state, lang, "menu_collection")),
        rich_para(&format!("<i>{}</i>", t(state, lang, "collection_hint"))),
    ]);
    let keyboard = InlineKeyboardMarkup::new(vec![
        vec![
            InlineKeyboardButton::callback(
                t(state, lang, "menu_favorites"),
                encode_nav("favindex", &[("page", "1"), ("sort", "date")]),
            ),
            InlineKeyboardButton::callback(t(state, lang, "menu_favlatest"), "hub:favlatest"),
        ],
        vec![
            InlineKeyboardButton::callback(t(state, lang, "fav_search_again_btn"), "hub:favsearch")
                .with_style("primary"),
            InlineKeyboardButton::callback(t(state, lang, "menu_series"), "hub:series"),
        ],
        vec![
            InlineKeyboardButton::callback(t(state, lang, "menu_export"), "hub:exportfav"),
            InlineKeyboardButton::callback(t(state, lang, "nav_menu"), encode_nav("menu", &[])),
        ],
    ]);
    (text, keyboard)
}

pub fn help_text(state: &Arc<AppState>, lang: &str) -> String {
    let mut blocks = vec![
        rich_title(&t(state, lang, "help_title")),
        rich_para(&format!("<i>{}</i>", t(state, lang, "help_intro"))),
    ];
    for (section_key, section) in HELP_SECTIONS {
        let specs: Vec<&CommandSpec> = COMMAND_CATALOG
            .iter()
            .filter(|s| s.section == *section && s.show_in_help && s.help_key.is_some())
            .collect();
        if specs.is_empty() {
            continue;
        }
        let body: String = specs
            .iter()
            .map(|spec| nl2br_paras(&t(state, lang, spec.help_key.unwrap())))
            .collect::<Vec<_>>()
            .join("");
        blocks.push(rich_details(
            &t(state, lang, section_key),
            &body,
            *section == "query",
        ));
    }
    let footer = [
        t(state, lang, "help_push_note"),
        t(state, lang, "help_free_text"),
        t(state, lang, "help_av_id"),
    ]
    .join("<br>");
    blocks.push(rich_footer(&footer));
    join_blocks(&blocks)
}

pub fn search_prompt(state: &Arc<AppState>, lang: &str) -> (String, InlineKeyboardMarkup) {
    let text = join_blocks(&[
        rich_title(&t(state, lang, "menu_search_actress")),
        nl2br_paras(&t(state, lang, "search_actress")),
        rich_footer(&t(state, lang, "help_av_id")),
    ]);
    let keyboard = InlineKeyboardMarkup::new(vec![vec![
        InlineKeyboardButton::callback(
            t(state, lang, "menu_history"),
            encode_nav("hist", &[("page", "1")]),
        ),
        InlineKeyboardButton::callback(t(state, lang, "nav_menu"), encode_nav("menu", &[])),
    ]]);
    (text, keyboard)
}

/// Guidance card shown wherever standalone magnet search used to live.
pub fn magnet_prompt(state: &Arc<AppState>, lang: &str) -> (String, InlineKeyboardMarkup) {
    let text = join_blocks(&[
        rich_title(&t(state, lang, "magnet_retired_title")),
        nl2br_paras(&t(state, lang, "magnet_retired_body")),
    ]);
    let keyboard = InlineKeyboardMarkup::new(vec![vec![
        InlineKeyboardButton::callback(
            t(state, lang, "menu_search_actress"),
            encode_nav("search", &[]),
        )
        .with_style("primary"),
        InlineKeyboardButton::callback(t(state, lang, "nav_menu"), encode_nav("menu", &[])),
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
                t(state, lang, "menu_settings"),
                encode_nav("settings", &[]),
            ),
        ],
        vec![InlineKeyboardButton::callback(
            t(state, lang, "nav_menu"),
            encode_nav("menu", &[]),
        )],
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
    let settings = state.favorites.get_push_settings(user_id).await;
    let mode = if settings.push_mode.is_empty() {
        "instant"
    } else {
        settings.push_mode.as_str()
    };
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
        .get(&current_lang)
        .cloned()
        .unwrap_or_else(|| current_lang.clone());
    let text = join_blocks(&[
        rich_title(&t(state, lang, "settings_title")),
        rich_para(&format!(
            "{}<br>{}",
            tf(state, lang, "settings_language", &[&lang_name]),
            tf(state, lang, "settings_push", &[&t(state, lang, mode_key)]),
        )),
        rich_para(&format!(
            "<i>{}</i>",
            t(state, lang, "settings_push_hint").replace('\n', "<br>")
        )),
        rich_footer(&t(state, lang, "settings_hint")),
    ]);
    let lang_button = |code: &str, label: &str, active: bool| {
        if active {
            InlineKeyboardButton::disabled(label).with_style("success")
        } else {
            InlineKeyboardButton::callback(label, format!("lang:{code}"))
        }
    };
    let mode_button = |code: &str, label: String, active: bool| {
        if active {
            InlineKeyboardButton::disabled(label).with_style("success")
        } else if code == "off" {
            InlineKeyboardButton::callback(label, format!("pushmode:{code}")).with_style("danger")
        } else {
            InlineKeyboardButton::callback(label, format!("pushmode:{code}"))
        }
    };
    let keyboard = InlineKeyboardMarkup::new(vec![
        vec![
            lang_button("zh_CN", "中文", current_lang == "zh_CN"),
            lang_button("en_US", "English", current_lang == "en_US"),
            lang_button("ja_JP", "日本語", current_lang == "ja_JP"),
        ],
        vec![
            mode_button(
                "instant",
                t(state, lang, "push_mode_instant_btn"),
                mode == "instant",
            ),
            mode_button(
                "digest",
                t(state, lang, "push_mode_digest_btn"),
                mode == "digest",
            ),
            mode_button("off", t(state, lang, "push_mode_off_btn"), mode == "off"),
        ],
        vec![
            InlineKeyboardButton::callback(t(state, lang, "menu_stats"), "hub:stats"),
            InlineKeyboardButton::callback(t(state, lang, "menu_help"), encode_nav("help", &[])),
        ],
        vec![InlineKeyboardButton::callback(
            t(state, lang, "nav_menu"),
            encode_nav("menu", &[]),
        )],
    ]);
    (text, keyboard)
}

/// Edit an existing rich card in place; if Telegram refuses, send a fresh rich card.
pub async fn edit_html_or_send(
    state: &Arc<AppState>,
    chat_id: i64,
    message_id: i64,
    text: &str,
    keyboard: Option<&InlineKeyboardMarkup>,
) {
    if let Err(err) = state
        .telegram
        .edit_message_rich_text(chat_id, message_id, text, keyboard)
        .await
    {
        tracing::debug!("编辑富文本消息失败，改为发送新消息: {err}");
        let _ = state.telegram.send_card(chat_id, text, keyboard).await;
    }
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
            SessionForm::Rich,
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
            SessionForm::Rich,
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
    "favfind",
];

const WAITING_DELAY_SECS: f64 = 0.7;
const WAITING_MIN_VISIBLE_SECS: f64 = 0.6;

struct WaitingState {
    finished: bool,
    shown: Option<(i64, i64, Instant)>,
}

/// Removes the delayed loading placeholder once it has stayed visible long enough.
pub struct WaitingGuard {
    state: Arc<Mutex<WaitingState>>,
    telegram: TelegramClient,
}

impl Drop for WaitingGuard {
    fn drop(&mut self) {
        let shown = {
            let mut state = self.state.lock();
            state.finished = true;
            state.shown.take()
        };
        if let Some((chat_id, message_id, shown_at)) = shown {
            spawn_delete_after_visibility(self.telegram.clone(), chat_id, message_id, shown_at);
        }
    }
}

fn spawn_delete_after_visibility(
    telegram: TelegramClient,
    chat_id: i64,
    message_id: i64,
    shown_at: Instant,
) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    handle.spawn(async move {
        let remaining = WAITING_MIN_VISIBLE_SECS - shown_at.elapsed().as_secs_f64();
        if remaining > 0.0 {
            tokio::time::sleep(Duration::from_secs_f64(remaining)).await;
        }
        let _ = telegram.delete_message(chat_id, message_id).await;
    });
}

/// Show a loading placeholder only when an operation is slow, like the Python version.
pub async fn waiting_reply(state: &Arc<AppState>, msg: &Message, text: String) -> WaitingGuard {
    let shared = Arc::new(Mutex::new(WaitingState {
        finished: false,
        shown: None,
    }));
    let task_state = shared.clone();
    let telegram = state.telegram.clone();
    let chat_id = msg.chat.id;
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs_f64(WAITING_DELAY_SECS)).await;
        if task_state.lock().finished {
            return;
        }
        let sent = match telegram
            .send_message(chat_id, &text, None, None, true)
            .await
        {
            Ok(message) => message,
            Err(err) => {
                tracing::debug!("发送加载提示失败: {err}");
                return;
            }
        };
        let shown_at = Instant::now();
        let mut guard = task_state.lock();
        if guard.finished {
            drop(guard);
            spawn_delete_after_visibility(
                telegram.clone(),
                sent.chat.id,
                sent.message_id,
                shown_at,
            );
        } else {
            guard.shown = Some((sent.chat.id, sent.message_id, shown_at));
        }
    });
    WaitingGuard {
        state: shared,
        telegram: state.telegram.clone(),
    }
}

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
        "favfind" => {
            crate::handlers::favorites::fav_find_page_action(state, update, q, &payload).await
        }
        _ => {}
    }
}

/// New hub actions are additive; old callbacks and nav links keep working.
pub async fn hub_callback(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) {
    let action = q.data.as_deref().and_then(|data| data.strip_prefix("hub:"));
    let Some(action) = action else {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    };
    // Paginated public series catalog: hub:seriesdiscover:<page>.
    if let Some(raw_page) = action.strip_prefix("seriesdiscover:") {
        let page = raw_page.trim().parse::<i64>().unwrap_or(1).max(1);
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        let Some(msg) = q.message.as_ref() else {
            return;
        };
        crate::handlers::series::series_discover_cmd(state, update, msg, page).await;
        return;
    }
    if !matches!(
        action,
        "discover"
            | "collection"
            | "series"
            | "favlatest"
            | "stats"
            | "exportfav"
            | "favsearch"
            | "favsearchcancel"
    ) {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    }
    let _ = state
        .telegram
        .answer_callback_query(&q.id, None, false)
        .await;
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    match action {
        "discover" | "collection" => {
            let Some(user) = update.effective_user() else {
                return;
            };
            let lang = lang_for_update(state, update).await;
            let (text, kb) = if action == "discover" {
                discover_view(state, &lang)
            } else {
                collection_view(state, &lang)
            };
            let data = q.data.as_deref().unwrap_or("");
            if let Err(err) = state
                .activity
                .show_rich(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
                .await
            {
                tracing::error!("hub {action} failed: {err}");
            }
        }
        "series" => crate::handlers::series::series_cmd(state, update, msg, &[]).await,
        "favlatest" => {
            crate::handlers::favorites::favorites_latest_cmd(state, update, msg, &[]).await
        }
        "stats" => crate::handlers::stats::stats_cmd(state, update, msg, &[]).await,
        "exportfav" => {
            crate::handlers::favorites::export_favorites_cmd(state, update, msg, &[]).await
        }
        "favsearch" => crate::handlers::favorites::fav_search_start(state, update, q).await,
        "favsearchcancel" => crate::handlers::favorites::fav_search_cancel(state, update, q).await,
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
                .show_rich(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
                .await;
        }
        "search" => {
            let (text, kb) = search_prompt(state, &lang);
            let _ = state
                .activity
                .show_rich(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
                .await;
        }
        "magnet" => {
            let (text, kb) = magnet_prompt(state, &lang);
            let _ = state
                .activity
                .show_rich(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
                .await;
        }
        "help" => {
            let text = help_text(state, &lang);
            let kb = help_keyboard(state, &lang);
            let _ = state
                .activity
                .show_rich(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
                .await;
        }
        "settings" => {
            let (text, kb) = settings_view(state, user.id, &lang).await;
            let _ = state
                .activity
                .show_rich(&state.telegram, data, msg, user.id, &text, Some(&kb), false)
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
        "favindex" => {
            let page_num = params
                .get("page")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(1);
            let sort = params.get("sort").map(|s| s.as_str()).unwrap_or("date");
            crate::handlers::favorites::favindex_action(state, update, q, page_num, sort).await;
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
        // Any button press leaves the "waiting for favorites search keyword" state;
        // `hub:favsearch` sets it again right after inside its own handler.
        if let Some(user) = update.effective_user() {
            crate::handlers::favorites::clear_fav_search(user.id);
        }
        let data = q.data.as_deref().unwrap_or("");
        if data.starts_with("pushmode:") {
            crate::handlers::push::push_mode_callback(&state, &update, q).await;
        } else if data.starts_with("lang:") {
            crate::handlers::settings::language_callback(&state, &update, q).await;
        } else if data.starts_with("cancel:") {
            crate::handlers::search::cancel_search_callback(&state, &update, q).await;
        } else if data.starts_with("hub:") {
            hub_callback(&state, &update, q).await;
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
        if let Some(user) = update.effective_user() {
            crate::handlers::favorites::clear_fav_search(user.id);
        }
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
            "series" => crate::handlers::series::series_cmd(&state, &update, msg, &args).await,
            "push" => crate::handlers::push::push_toggle_cmd(&state, &update, msg, &args).await,
            "admin" => crate::handlers::admin::admin_cmd(&state, &update, msg, &args).await,
            _ => {}
        }
        return true;
    }
    crate::handlers::search::on_text(&state, &update, msg).await;
    true
}

#[cfg(test)]
mod rich_send_tests {
    use super::*;
    use crate::config::BotConfig;
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct Mock {
        base_url: String,
        methods: Arc<Mutex<Vec<(String, Value)>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Mock {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    /// Mock Telegram API: every method succeeds, responses mirror `message_id`.
    async fn start_mock() -> Mock {
        start_mock_with(false).await
    }

    /// Mock Telegram API; when `edit_fails`, `editMessageText` returns a 400 error.
    async fn start_mock_with(edit_fails: bool) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let methods = Arc::new(Mutex::new(Vec::new()));
        let methods_bg = methods.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let methods = methods_bg.clone();
                tokio::spawn(async move {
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
                    let response = if method == "sendChatAction" || method == "deleteMessage" {
                        json!({"ok": true, "result": true})
                    } else if method == "editMessageText" && edit_fails {
                        json!({"ok": false, "error_code": 400, "description": "Bad Request: message can't be edited"})
                    } else {
                        let id = body
                            .get("message_id")
                            .and_then(Value::as_i64)
                            .or_else(|| body.get("chat_id").and_then(Value::as_i64))
                            .unwrap_or(1);
                        json!({"ok": true, "result": {"message_id": id, "chat": {"id": body.get("chat_id").and_then(Value::as_i64).unwrap_or(0), "type": "private"}, "rich_message": {"html": ""}}})
                    };
                    methods.lock().push((method, body.clone()));
                    let text = response.to_string();
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        text.len(),
                        text
                    );
                    let _ = stream.write_all(reply.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        Mock {
            base_url: format!("http://{addr}"),
            methods,
            task,
        }
    }

    async fn mock_state(mock: &Mock) -> (Arc<AppState>, tempfile::TempDir) {
        let dir = tempfile::TempDir::new().unwrap();
        let cfg = BotConfig::test_default(dir.path().join("c.db").to_string_lossy().into_owned());
        let state = crate::app::AppState::new_for_test(cfg).await.unwrap();
        let telegram = TelegramClient::new("test-token", "")
            .unwrap()
            .with_base_url(mock.base_url.clone());
        let state = Arc::new(AppState {
            config: state.config.clone(),
            service: state.service.clone(),
            favorites: state.favorites.clone(),
            search_cache: state.search_cache.clone(),
            callback: state.callback.clone(),
            telegram,
            activity: state.activity.clone(),
            cover_cache: state.cover_cache.clone(),
            start_time: state.start_time,
            start_unix: state.start_unix,
        });
        (state, dir)
    }

    fn msg(user_id: i64, message_id: i64, text: &str) -> Update {
        Update {
            update_id: 1,
            message: Some(Message {
                message_id,
                chat: Chat {
                    id: user_id,
                    chat_type: "private".to_string(),
                    ..Default::default()
                },
                from: Some(User {
                    id: user_id,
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

    fn sent_rich(mock: &Mock) -> Vec<(String, Value)> {
        let calls = mock.methods.lock().clone();
        calls
            .into_iter()
            .filter(|(m, _)| m == "sendRichMessage" || m == "editMessageText")
            .collect()
    }

    #[tokio::test]
    async fn start_help_and_language_use_rich_sessions() {
        let mock = start_mock().await;
        let (state, _dir) = mock_state(&mock).await;

        let update = msg(7, 10, "/start");
        start(&state, &update, update.message.as_ref().unwrap(), &[]).await;
        let calls = sent_rich(&mock);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "sendRichMessage");
        let html = calls[0].1["rich_message"]["html"].as_str().unwrap();
        assert!(html.starts_with("<h3>🏠 主菜单</h3>"), "{html}");
        assert!(!html.contains("〔"), "{html}");
        assert_eq!(
            calls[0].1["rich_message"]["skip_entity_detection"],
            json!(true)
        );
        assert_eq!(
            calls[0].1["reply_markup"]["inline_keyboard"][0][0]["style"],
            json!("primary")
        );
        assert_eq!(state.activity.get(7).unwrap().form, SessionForm::Rich);

        let update = msg(7, 11, "/help");
        help_cmd(&state, &update, update.message.as_ref().unwrap(), &[]).await;
        let calls = sent_rich(&mock);
        // The old rich session message (10) is deleted and a new rich card sent.
        let rich_calls: Vec<_> = calls
            .iter()
            .filter(|(m, _)| m == "sendRichMessage")
            .collect();
        assert!(!rich_calls.is_empty());
        let html = rich_calls.last().unwrap().1["rich_message"]["html"]
            .as_str()
            .unwrap();
        assert!(html.starts_with("<h3>📖 使用帮助</h3>"), "{html}");
        assert!(
            html.contains("<details open><summary>🔍 查询</summary>"),
            "{html}"
        );
        assert!(!html.contains("〔 帮助 〕"), "{html}");

        // /language (no args) sends the rich settings card; active lang is disabled.
        let update = msg(7, 12, "/language");
        crate::handlers::settings::language_cmd(
            &state,
            &update,
            update.message.as_ref().unwrap(),
            &[],
        )
        .await;
        let calls = sent_rich(&mock);
        let rich_calls: Vec<_> = calls
            .iter()
            .filter(|(m, _)| m == "sendRichMessage")
            .collect();
        let settings = rich_calls.last().unwrap();
        let html = settings.1["rich_message"]["html"].as_str().unwrap();
        assert!(html.starts_with("<h3>⚙️ 设置</h3>"), "{html}");
        assert!(html.contains("<footer>"), "{html}");
        let btn = &settings.1["reply_markup"]["inline_keyboard"][0][0];
        assert_eq!(btn["text"], json!("中文"));
        assert_eq!(btn["disabled"], json!({}));
        assert_eq!(btn["style"], json!("success"));
        assert!(btn.get("callback_data").is_none());
        let other = &settings.1["reply_markup"]["inline_keyboard"][0][1];
        assert_eq!(other["callback_data"], json!("lang:en_US"));
        let off = &settings.1["reply_markup"]["inline_keyboard"][1][2];
        assert_eq!(off["callback_data"], json!("pushmode:off"));
        assert_eq!(off["style"], json!("danger"));

        // /language invalid → v3 card.
        let update = msg(7, 13, "/language xx");
        crate::handlers::settings::language_cmd(
            &state,
            &update,
            update.message.as_ref().unwrap(),
            &["xx".to_string()],
        )
        .await;
        let calls = sent_rich(&mock);
        let rich_calls: Vec<_> = calls
            .iter()
            .filter(|(m, _)| m == "sendRichMessage")
            .collect();
        let html = rich_calls.last().unwrap().1["rich_message"]["html"]
            .as_str()
            .unwrap();
        assert!(html.starts_with("<h3>⚙️ 设置</h3>"), "{html}");
        assert!(html.contains("<p>不支持的语言代码"), "{html}");

        // /language ja_JP → v3 confirmation card.
        let update = msg(7, 14, "/language ja_JP");
        crate::handlers::settings::language_cmd(
            &state,
            &update,
            update.message.as_ref().unwrap(),
            &["ja_JP".to_string()],
        )
        .await;
        let calls = sent_rich(&mock);
        let rich_calls: Vec<_> = calls
            .iter()
            .filter(|(m, _)| m == "sendRichMessage")
            .collect();
        let html = rich_calls.last().unwrap().1["rich_message"]["html"]
            .as_str()
            .unwrap();
        assert!(html.starts_with("<h3>⚙️ 設定</h3>"), "{html}");
        assert!(html.contains("日本語"), "{html}");
    }

    #[tokio::test]
    async fn stats_history_and_nav_pages_render_v3_rich_blocks() {
        let mock = start_mock().await;
        let (state, _dir) = mock_state(&mock).await;
        state.favorites.sync_user(7, None, None, None).await;

        // Empty stats → title + stats_empty paragraph.
        let update = msg(7, 20, "/stats");
        crate::handlers::stats::stats_cmd(&state, &update, update.message.as_ref().unwrap(), &[])
            .await;
        let calls = sent_rich(&mock);
        let html = calls[0].1["rich_message"]["html"].as_str().unwrap();
        assert!(html.starts_with("<h3>📊 使用统计</h3>"), "{html}");
        assert!(html.contains("<p>📊 暂无统计数据。</p>"), "{html}");

        // Stats with data → table with a row per metric.
        state.favorites.increment_stat("total_searches", 3).await;
        state
            .favorites
            .increment_stat("total_favorites_added", 2)
            .await;
        let update = msg(7, 21, "/stats");
        crate::handlers::stats::stats_cmd(&state, &update, update.message.as_ref().unwrap(), &[])
            .await;
        let calls = sent_rich(&mock);
        let html = calls.last().unwrap().1["rich_message"]["html"]
            .as_str()
            .unwrap();
        assert!(html.starts_with("<h3>📊 使用统计</h3>"), "{html}");
        assert!(html.contains("<p><i>"), "{html}");
        assert!(html.contains("<table bordered striped>"), "{html}");
        assert!(html.contains("<tr><td>"), "{html}");
        assert!(html.contains("<td>3</td>"), "{html}");
        assert!(!html.contains("<code>"), "{html}");
        assert!(
            calls.last().unwrap().1["reply_markup"]["inline_keyboard"][0][0]
                .get("style")
                .is_none()
        );

        // History with rows → 01 items + footer with hint.
        assert!(state.favorites.record_favorite_query(7, "三上悠亜").await);
        let update = msg(7, 22, "/history");
        crate::handlers::history::history_cmd(
            &state,
            &update,
            update.message.as_ref().unwrap(),
            &[],
        )
        .await;
        let calls = sent_rich(&mock);
        let html = calls.last().unwrap().1["rich_message"]["html"]
            .as_str()
            .unwrap();
        assert!(html.starts_with("<h3>🕘 最近搜索</h3>"), "{html}");
        assert!(html.contains("<p><i>📊 共 1 条记录</i></p>"), "{html}");
        assert!(
            html.contains("<p><b>01</b>  <b>三上悠亜</b>  <i>"),
            "{html}"
        );
        assert!(html.contains("<footer>"), "{html}");
        assert!(html.ends_with("</footer>"), "{html}");

        // nav:page:settings on the rich session edits via rich_message in place.
        let session_id = state.activity.get(7).unwrap().message_ids[0];
        let update = Update {
            callback_query: Some(CallbackQuery {
                id: "cb1".to_string(),
                from: User {
                    id: 7,
                    ..Default::default()
                },
                message: Some(Message {
                    message_id: session_id,
                    chat: Chat {
                        id: 7,
                        chat_type: "private".to_string(),
                        ..Default::default()
                    },
                    reply_markup: Some(InlineKeyboardMarkup::new(vec![vec![
                        InlineKeyboardButton::callback("Main Menu", "nav:page:menu"),
                    ]])),
                    ..Default::default()
                }),
                data: Some("nav:page:settings".to_string()),
            }),
            ..Default::default()
        };
        crate::handlers::common::nav_callback(
            &state,
            &update,
            update.callback_query.as_ref().unwrap(),
        )
        .await;
        let calls = sent_rich(&mock);
        let edit = calls
            .iter()
            .find(|(m, _)| m == "editMessageText")
            .expect("rich edit");
        assert_eq!(edit.1["message_id"], json!(session_id));
        assert!(edit.1.get("text").is_none());
        assert!(
            edit.1["rich_message"]["html"]
                .as_str()
                .unwrap()
                .starts_with("<h3>⚙️ 设置</h3>")
        );
    }

    #[tokio::test]
    async fn edit_html_or_send_edits_rich_in_place_and_falls_back_to_send() {
        let mock = start_mock().await;
        let (state, _dir) = mock_state(&mock).await;
        edit_html_or_send(&state, 5, 77, "<h3>T</h3><p>B</p>", None).await;
        let calls = sent_rich(&mock);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "editMessageText");
        assert_eq!(calls[0].1["message_id"], json!(77));
        assert!(calls[0].1.get("text").is_none());
        assert_eq!(
            calls[0].1["rich_message"],
            json!({"html": "<h3>T</h3><p>B</p>", "skip_entity_detection": true})
        );

        // When the rich edit is refused, a fresh rich card is sent instead.
        let failing = start_mock_with(true).await;
        let (state, _dir) = mock_state(&failing).await;
        edit_html_or_send(&state, 5, 77, "<h3>T</h3><p>B</p>", None).await;
        let calls = sent_rich(&failing);
        let methods: Vec<&str> = calls.iter().map(|(m, _)| m.as_str()).collect();
        assert_eq!(methods, vec!["editMessageText", "sendRichMessage"]);
        assert_eq!(
            calls[1].1["rich_message"],
            json!({"html": "<h3>T</h3><p>B</p>", "skip_entity_detection": true})
        );
        assert_eq!(calls[1].1["chat_id"], json!(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_hides_retired_standalone_magnet_commands() {
        for locale in ["zh_CN", "en_US", "ja_JP"] {
            let names: Vec<String> = commands_for(locale)
                .into_iter()
                .map(|command| command.command)
                .collect();
            for retired in ["search", "magnet", "m"] {
                assert!(
                    !names.iter().any(|name| name == retired),
                    "{locale} catalog still lists {retired}: {names:?}"
                );
            }
            for present in [
                "start",
                "help",
                "s",
                "rank",
                "rookie",
                "history",
                "favlatest",
            ] {
                assert!(
                    names.iter().any(|name| name == present),
                    "{locale} catalog missing {present}: {names:?}"
                );
            }
        }
    }

    #[test]
    fn startup_message_does_not_advertise_retired_magnet_commands() {
        for lang in ["zh_CN", "en_US", "ja_JP"] {
            let i18n = I18nService::new(lang);
            let text = startup_message_text(&i18n, "1.0.0", lang);
            for retired in ["/search", "/magnet", "/m "] {
                assert!(
                    !text.contains(retired),
                    "{lang} startup message still advertises {retired}: {text}"
                );
            }
        }
    }

    #[test]
    fn signed_action_prefixes_keep_contextual_magnet_actions() {
        for prefix in ["magnet", "copymagnet", "search", "works", "workdetail"] {
            assert!(
                ACT_PREFIXES.contains(&prefix),
                "contextual act prefix {prefix} must stay accepted"
            );
        }
    }

    fn button_styles(kb: &InlineKeyboardMarkup) -> Vec<(String, Option<String>, bool)> {
        kb.inline_keyboard
            .iter()
            .flatten()
            .map(|b| (b.text.clone(), b.style.clone(), b.disabled.is_some()))
            .collect()
    }

    #[tokio::test]
    async fn settings_view_disables_active_language_and_push_mode() {
        let dir = tempfile::TempDir::new().unwrap();
        let cfg = crate::config::BotConfig::test_default(
            dir.path().join("c.db").to_string_lossy().into_owned(),
        );
        let state = crate::app::AppState::new_for_test(cfg).await.unwrap();
        state.favorites.set_user_language(1001, "en_US").await;
        state.favorites.set_push_mode(1001, "off").await;
        let (text, kb) = settings_view(&state, 1001, "en_US").await;
        assert!(text.starts_with("<h3>⚙️ Settings</h3>"), "text={text}");
        assert!(!text.contains("〔"), "text={text}");
        assert!(text.contains("<footer>"), "text={text}");
        assert!(!text.contains("✓"), "no checkmark prefix: {text}");
        // No nested block tags: nl2br_paras output is inserted as blocks directly.
        assert!(!text.contains("<p><p>"), "nested paragraphs: {text}");
        assert!(!text.contains("</p></p>"), "nested paragraphs: {text}");
        // The three push-hint lines keep their italic wrapper and turn newlines into <br>.
        assert!(
            text.contains(
                "<p><i>💡 Instant: notify as soon as a new work appears<br>Daily digest: one combined message per day (favorites and series)<br>While push is on, a 3-day favorites report is sent every 3 days</i></p>"
            ),
            "push hint line breaks: {text}"
        );
        let joined = text
            .replace("</p>\n\n", "")
            .replace("</h3>\n\n", "")
            .replace("</footer>", "");
        assert!(
            !joined.contains('\n'),
            "raw newline inside a single block (should be <br>): {text}"
        );
        let rows = &kb.inline_keyboard;
        assert_eq!(rows.len(), 4);
        // Language row: active one disabled + success, no callback_data.
        assert_eq!(rows[0][0].callback_data.as_deref(), Some("lang:zh_CN"));
        assert_eq!(rows[0][0].style, None);
        assert!(rows[0][1].disabled.is_some());
        assert_eq!(rows[0][1].text, "English");
        assert_eq!(rows[0][1].callback_data, None);
        assert_eq!(rows[0][1].style.as_deref(), Some("success"));
        assert_eq!(rows[0][2].callback_data.as_deref(), Some("lang:ja_JP"));
        // Push-mode row: active mode disabled + success, unselected off is danger.
        assert_eq!(
            rows[1][0].callback_data.as_deref(),
            Some("pushmode:instant")
        );
        assert_eq!(rows[1][0].style, None);
        assert_eq!(rows[1][1].callback_data.as_deref(), Some("pushmode:digest"));
        assert_eq!(rows[1][1].style, None);
        assert!(rows[1][2].disabled.is_some());
        assert_eq!(rows[1][2].callback_data, None);
        assert_eq!(rows[1][2].style.as_deref(), Some("success"));
        // Help/stats/back remain default.
        let rest: Vec<_> = rows[2..]
            .iter()
            .flatten()
            .map(|b| button_styles(&InlineKeyboardMarkup::new(vec![vec![b.clone()]])))
            .collect();
        for row in rest {
            assert!(row[0].1.is_none() && !row[0].2, "default button expected");
        }

        // User 1002 has no stored mode: effective default is "instant".
        let (_, kb) = settings_view(&state, 1002, "zh_CN").await;
        let rows = &kb.inline_keyboard;
        assert!(rows[0][0].disabled.is_some());
        assert_eq!(rows[0][0].style.as_deref(), Some("success"));
        assert_eq!(rows[0][1].callback_data.as_deref(), Some("lang:en_US"));
        assert!(rows[1][0].disabled.is_some());
        assert_eq!(rows[1][0].style.as_deref(), Some("success"));
        assert_eq!(rows[1][0].callback_data, None);
        assert_eq!(rows[1][1].callback_data.as_deref(), Some("pushmode:digest"));
        assert_eq!(rows[1][1].style, None);
        assert_eq!(rows[1][2].callback_data.as_deref(), Some("pushmode:off"));
        assert_eq!(rows[1][2].style.as_deref(), Some("danger"));
    }

    #[tokio::test]
    async fn rich_views_never_nest_paragraph_blocks_in_any_locale() {
        let dir = tempfile::TempDir::new().unwrap();
        let cfg = crate::config::BotConfig::test_default(
            dir.path().join("c.db").to_string_lossy().into_owned(),
        );
        let state = crate::app::AppState::new_for_test(cfg).await.unwrap();
        for lang in ["zh_CN", "en_US", "ja_JP"] {
            let (search, _) = search_prompt(&state, lang);
            let (magnet, _) = magnet_prompt(&state, lang);
            let (settings, _) = settings_view(&state, 991, lang).await;
            let help = help_text(&state, lang);
            let menu = menu_text(&state, lang);
            let (discover, _) = discover_view(&state, lang);
            let (collection, _) = collection_view(&state, lang);
            for (name, html) in [
                ("search", &search),
                ("magnet", &magnet),
                ("settings", &settings),
                ("help", &help),
                ("menu", &menu),
                ("discover", &discover),
                ("collection", &collection),
            ] {
                assert!(
                    !html.contains("<p><p>") && !html.contains("</p></p>"),
                    "{lang} {name} has nested paragraphs: {html}"
                );
                // Every block is a known Rich block tag; no raw newline survives inside a block.
                let joined = html
                    .replace("</p>\n\n", "")
                    .replace("</h3>\n\n", "")
                    .replace("</h4>\n\n", "")
                    .replace("</details>\n\n", "")
                    .replace("</footer>", "");
                assert!(
                    !joined.contains('\n'),
                    "{lang} {name} keeps raw newline inside a block: {html}"
                );
            }
            // Multi-line settings push hint keeps italic and uses <br> between lines.
            assert!(
                settings.contains("<p><i>")
                    && settings.contains("<br>")
                    && settings.contains("</i></p>"),
                "{lang} settings push hint: {settings}"
            );
        }
    }

    #[tokio::test]
    async fn menu_and_navigation_views_use_v3_rich_blocks() {
        let dir = tempfile::TempDir::new().unwrap();
        let cfg = crate::config::BotConfig::test_default(
            dir.path().join("c.db").to_string_lossy().into_owned(),
        );
        let state = crate::app::AppState::new_for_test(cfg).await.unwrap();

        let menu = menu_text(&state, "zh_CN");
        assert_eq!(
            menu,
            "<h3>🏠 主菜单</h3>\n\n<p>👋 欢迎回来。女优资料、作品、磁力与收藏，都在这里。<br>发送女优名开始查询；磁力在作品卡片里。</p>"
        );
        let kb = menu_keyboard(&state, "zh_CN");
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:search")
        );
        assert_eq!(kb.inline_keyboard[0][0].style.as_deref(), Some("primary"));
        for b in kb
            .inline_keyboard
            .iter()
            .flatten()
            .filter(|b| b.text != t(&state, "zh_CN", "menu_search_actress"))
        {
            assert!(
                b.style.is_none(),
                "only search should be primary: {:?}",
                b.text
            );
        }
        assert!(!menu.contains("〔"));

        let (discover, _) = discover_view(&state, "en_US");
        assert!(discover.starts_with("<h3>🧭 Discover</h3>"), "{discover}");
        assert!(discover.contains("<p><i>"), "{discover}");
        assert!(!discover.contains("〔"), "{discover}");
        let (collection, _) = collection_view(&state, "en_US");
        assert!(
            collection.starts_with("<h3>⭐ Collection</h3>"),
            "{collection}"
        );
        assert!(collection.contains("<p><i>"), "{collection}");

        let help = help_text(&state, "zh_CN");
        assert!(help.starts_with("<h3>📖 使用帮助</h3>"), "{help}");
        assert!(
            help.contains("<details open><summary>🔍 查询</summary>"),
            "{help}"
        );
        assert!(
            help.contains("<details><summary>🧭 发现</summary>"),
            "{help}"
        );
        assert!(
            help.contains("<details><summary>⭐ 收藏</summary>"),
            "{help}"
        );
        assert!(
            help.contains("<details><summary>📦 更多</summary>"),
            "{help}"
        );
        assert!(
            help.contains("<footer>") && help.ends_with("</footer>"),
            "{help}"
        );
        assert!(help.contains("</footer>") && help.matches("<footer>").count() == 1);
        assert!(!help.contains("〔 帮助 〕"), "{help}");

        let (search, _) = search_prompt(&state, "zh_CN");
        assert!(search.starts_with("<h3>🔍 搜索女优</h3>"), "{search}");
        assert!(search.contains("<footer>"), "{search}");
        assert!(!search.contains("〔"), "{search}");
        assert!(!search.contains("<p><p>"), "nested paragraphs: {search}");
        assert!(!search.contains("</p></p>"), "nested paragraphs: {search}");
        assert!(
            search.contains(
                "<p>🔍 发送女优名字进行查询，例如：<br>三上悠亚<br>明日花キララ<br>Yua Mikami</p>"
            ),
            "search_actress lines should join with <br>: {search}"
        );

        let (magnet, kb) = magnet_prompt(&state, "zh_CN");
        assert!(
            magnet.starts_with("<h3>🧲 磁力搜索已移到作品卡片</h3>"),
            "{magnet}"
        );
        assert!(!magnet.contains("<p><p>"), "nested paragraphs: {magnet}");
        assert!(!magnet.contains("</p></p>"), "nested paragraphs: {magnet}");
        assert!(
            magnet.contains("<p>现在不单独开放磁力搜索。</p><p>先查询女优"),
            "magnet_retired_body paragraphs: {magnet}"
        );
        assert!(!magnet.contains("〔"), "{magnet}");
        assert_eq!(kb.inline_keyboard[0][0].style.as_deref(), Some("primary"));
        assert!(kb.inline_keyboard[0][1].style.is_none());
    }
}
