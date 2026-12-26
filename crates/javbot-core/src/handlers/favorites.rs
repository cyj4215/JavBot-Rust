use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::favorites::{
    FavCardInfo, fav_total_pages, favorite_card_caption_fits, filter_favorites_local,
    format_fav_search_prompt, format_fav_search_results, format_favorites_index,
    normalize_fav_search_keyword, render_favorite_card, sort_favorites,
};
use crate::formatters::profile::valid_http_url;
use crate::handlers::common::{
    empty_favorites_markup, is_allowed, lang_for_update, make_translator, t, tf,
};
use crate::models::{ActressProfile, FavoriteEntry, MergedWork, SocialLink, WikiExtra};
use crate::navigation::encode_nav;
use crate::telegram::{
    CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, Message, PhotoInput, Update,
};
use crate::util::html::escape_html;
use crate::util::timefmt;
use futures_util::future::FutureExt;
use futures_util::stream::{self, StreamExt};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

static NAME_SPLIT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[,;，；]+").expect("valid name split regex"));
/// `/favlatest` still queries the latest works of only the most recent 200
/// favorites (a per-actress lookup protection); the catalogue, local search,
/// `favlist` and undo use the complete list.
const FAVORITES_LATEST_LIMIT: i64 = 200;
/// Local favorites search waits this long for the keyword, then expires.
const FAV_SEARCH_TTL: Duration = Duration::from_secs(180);
/// Upper bound for the per-user pending map (expired entries are pruned on access).
const FAV_SEARCH_MAX_PENDING: usize = 10_000;
const BATCH_SIZE: usize = 10;
const MAX_TEXT_LEN: usize = 3800;

#[derive(Debug, Clone, Copy)]
struct PendingFavSearch {
    chat_id: i64,
    started: Instant,
}

static PENDING_FAV_SEARCH: LazyLock<parking_lot::Mutex<HashMap<i64, PendingFavSearch>>> =
    LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

/// Drop entries older than `FAV_SEARCH_TTL`.
fn prune_pending_fav_search(pending: &mut HashMap<i64, PendingFavSearch>, now: Instant) {
    pending.retain(|_, entry| now.saturating_duration_since(entry.started) < FAV_SEARCH_TTL);
}

/// Remove the pending favorites-search state of a user (on callbacks, commands,
/// cancel, or after the keyword is consumed).
pub fn clear_fav_search(user_id: i64) {
    let mut pending = PENDING_FAV_SEARCH.lock();
    prune_pending_fav_search(&mut pending, Instant::now());
    pending.remove(&user_id);
}

fn set_pending_fav_search(user_id: i64, chat_id: i64) {
    let now = Instant::now();
    let mut pending = PENDING_FAV_SEARCH.lock();
    prune_pending_fav_search(&mut pending, now);
    if pending.len() >= FAV_SEARCH_MAX_PENDING && !pending.contains_key(&user_id) {
        return;
    }
    pending.insert(
        user_id,
        PendingFavSearch {
            chat_id,
            started: now,
        },
    );
}

/// Consume a pending favorites-search state if it belongs to this user/chat and
/// has not expired. Empty keywords are not consumed (returns `false`).
fn take_pending_fav_search(user_id: i64, chat_id: i64) -> bool {
    let now = Instant::now();
    let mut pending = PENDING_FAV_SEARCH.lock();
    prune_pending_fav_search(&mut pending, now);
    match pending.get(&user_id) {
        Some(entry) if entry.chat_id == chat_id => {
            pending.remove(&user_id);
            true
        }
        _ => false,
    }
}

/// True while the user has a live favorites-search prompt waiting for a keyword.
pub fn has_pending_fav_search(user_id: i64) -> bool {
    let now = Instant::now();
    let mut pending = PENDING_FAV_SEARCH.lock();
    prune_pending_fav_search(&mut pending, now);
    pending.contains_key(&user_id)
}

fn parse_actress_names(query: &str) -> Vec<String> {
    NAME_SPLIT
        .split(query)
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .map(|part| part.to_string())
        .collect()
}

fn fuzzy_match(input_name: &str, fav_name: &str) -> bool {
    let input = input_name.trim().to_lowercase();
    let fav = fav_name.trim().to_lowercase();
    if input == fav {
        return true;
    }
    input.contains(&fav) || fav.contains(&input)
}

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// Bodies of the favorites texts already carry their own bold heading
/// (`<b>已收藏</b>`, `<b>用法</b>`, …); no shelf tag is prepended.
fn tagged(_state: &Arc<AppState>, _lang: &str, _tag_key: &str, body: &str) -> String {
    body.to_string()
}

fn menu_only_keyboard(state: &Arc<AppState>, lang: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        t(state, lang, "nav_menu"),
        encode_nav("menu", &[]),
    )]])
}

fn favorites_menu_keyboard(state: &Arc<AppState>, lang: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![vec![
        InlineKeyboardButton::callback(
            t(state, lang, "menu_favorites"),
            encode_nav("favindex", &[("page", "1"), ("sort", "date")]),
        ),
        InlineKeyboardButton::callback(t(state, lang, "nav_menu"), encode_nav("menu", &[])),
    ]])
}

fn build_fav_latest_keyboard(
    refresh_label: &str,
    back_label: &str,
    menu_label: &str,
) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![
        vec![
            InlineKeyboardButton::callback(refresh_label, "hub:favlatest"),
            InlineKeyboardButton::callback(back_label, "hub:collection"),
        ],
        vec![InlineKeyboardButton::callback(
            menu_label,
            encode_nav("menu", &[]),
        )],
    ])
}

/// Navigation always attached to a favorites-latest result (footer, empty, failure):
/// refresh the query, return to the collection hub, or open the main menu.
fn fav_latest_keyboard(state: &Arc<AppState>, lang: &str) -> InlineKeyboardMarkup {
    build_fav_latest_keyboard(
        &t(state, lang, "fav_latest_refresh"),
        &t(state, lang, "nav_back_collection"),
        &t(state, lang, "nav_menu"),
    )
}

async fn deny_command(state: &Arc<AppState>, msg: &Message, update: &Update) -> bool {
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

async fn deny_callback(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) -> bool {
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

async fn reply_html(
    state: &Arc<AppState>,
    chat_id: i64,
    text: &str,
    keyboard: Option<&InlineKeyboardMarkup>,
) {
    if let Err(err) = state
        .telegram
        .send_message(chat_id, text, Some("HTML"), keyboard, true)
        .await
    {
        tracing::error!("发送消息失败: {err}");
    }
}

async fn answer_callback(
    state: &Arc<AppState>,
    q: &CallbackQuery,
    text: Option<&str>,
    alert: bool,
) {
    if let Err(err) = state
        .telegram
        .answer_callback_query(&q.id, text, alert)
        .await
    {
        tracing::debug!("回答回调查询失败: {err}");
    }
}

async fn send_waiting(state: &Arc<AppState>, chat_id: i64, text: &str) -> Option<Message> {
    match state
        .telegram
        .send_message(chat_id, text, Some("HTML"), None, true)
        .await
    {
        Ok(msg) => Some(msg),
        Err(err) => {
            tracing::debug!("发送加载提示失败: {err}");
            None
        }
    }
}

async fn edit_waiting(
    state: &Arc<AppState>,
    waiting: Option<&Message>,
    chat_id: i64,
    text: &str,
    keyboard: Option<&InlineKeyboardMarkup>,
) {
    if let Some(waiting) = waiting {
        if let Err(err) = state
            .telegram
            .edit_message_text(
                waiting.chat.id,
                waiting.message_id,
                text,
                Some("HTML"),
                keyboard,
                true,
            )
            .await
        {
            tracing::debug!("编辑加载消息失败，改为发送新消息: {err}");
            reply_html(state, chat_id, text, keyboard).await;
        }
    } else {
        reply_html(state, chat_id, text, keyboard).await;
    }
}

pub async fn favorite_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, args: &[String]) {
    if !deny_command(state, msg, update).await {
        return;
    }
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;

    let query = args.join(" ");
    let query = query.trim();
    if query.is_empty() {
        let text = tagged(
            state,
            &lang,
            "tag_favorites",
            &t(state, &lang, "fav_add_usage"),
        );
        let keyboard = menu_only_keyboard(state, &lang);
        reply_html(state, msg.chat.id, &text, Some(&keyboard)).await;
        return;
    }

    let actress_names = parse_actress_names(query);
    tracing::info!("原始查询字符串: {query}");
    tracing::info!("最终的女优名字列表: {actress_names:?}");
    tracing::info!("女优名字数量: {}", actress_names.len());
    if actress_names.is_empty() {
        let text = tagged(
            state,
            &lang,
            "tag_favorites",
            &t(state, &lang, "fav_no_valid"),
        );
        let keyboard = menu_only_keyboard(state, &lang);
        reply_html(state, msg.chat.id, &text, Some(&keyboard)).await;
        return;
    }

    let _ = state
        .favorites
        .sync_user(
            user.id,
            user.username.as_deref(),
            Some(user.first_name.as_str()),
            user.last_name.as_deref(),
        )
        .await;

    let waiting = send_waiting(
        state,
        msg.chat.id,
        &tf(
            state,
            &lang,
            "fav_querying",
            &[&actress_names.len().to_string()],
        ),
    )
    .await;

    let mut results: Vec<String> = Vec::new();
    for actress_name in &actress_names {
        let profile: ActressProfile = state.service.query_profile_async(actress_name).await;
        if !profile.found {
            results.push(tf(state, &lang, "fav_found", &[&escape_html(actress_name)]));
            continue;
        }

        let star_name = profile
            .star_name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| actress_name.clone());
        let actress_data: Option<Value> = profile
            .extra_info
            .as_ref()
            .and_then(|extra| serde_json::to_value(extra).ok())
            .map(|value| serde_json::json!({ "extra_info": value }));

        let success = state
            .favorites
            .add_favorite(
                user.id,
                &star_name,
                profile.star_id.as_deref(),
                actress_data.as_ref(),
            )
            .await;
        if success {
            let mut parts = vec![tf(state, &lang, "fav_added", &[&escape_html(&star_name)])];
            let latest: Vec<&MergedWork> = profile
                .latest_works
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter(|work| !work.id.trim().is_empty())
                .take(3)
                .collect();
            if !latest.is_empty() {
                parts.push(t(state, &lang, "fav_latest_works"));
                for work in latest {
                    let id = escape_html(work.id.trim());
                    let title = escape_html(&take_chars(work.title.trim(), 80));
                    let date = work.date.trim();
                    if !date.is_empty() && date != "未知" {
                        let date = escape_html(date);
                        parts.push(tf(state, &lang, "fav_work_line", &[&id, &title, &date]));
                    } else {
                        parts.push(tf(state, &lang, "fav_work_line_no_date", &[&id, &title]));
                    }
                }
            }
            results.push(parts.join("\n"));
            let _ = state
                .favorites
                .increment_stat("total_favorites_added", 1)
                .await;
        } else {
            results.push(tf(
                state,
                &lang,
                "fav_add_failed",
                &[&escape_html(&star_name)],
            ));
        }
    }

    let mut text = format!(
        "{}{}",
        results.join("\n"),
        t(state, &lang, "fav_myfav_hint")
    );
    if text.chars().count() > MAX_TEXT_LEN {
        text = format!("{}…", take_chars(&text, MAX_TEXT_LEN));
    }
    let keyboard = favorites_menu_keyboard(state, &lang);
    edit_waiting(state, waiting.as_ref(), msg.chat.id, &text, Some(&keyboard)).await;
}

pub async fn unfavorite_cmd(
    state: &Arc<AppState>,
    update: &Update,
    msg: &Message,
    args: &[String],
) {
    if !deny_command(state, msg, update).await {
        return;
    }
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;

    let query = args.join(" ");
    let query = query.trim();
    if query.is_empty() {
        let text = tagged(
            state,
            &lang,
            "tag_favorites",
            &t(state, &lang, "fav_unfav_usage"),
        );
        let keyboard = menu_only_keyboard(state, &lang);
        reply_html(state, msg.chat.id, &text, Some(&keyboard)).await;
        return;
    }

    let actress_names = parse_actress_names(query);
    tracing::info!("原始查询字符串: {query}");
    tracing::info!("最终的女优名字列表: {actress_names:?}");
    tracing::info!("女优名字数量: {}", actress_names.len());
    if actress_names.is_empty() {
        let text = tagged(
            state,
            &lang,
            "tag_favorites",
            &t(state, &lang, "fav_no_valid"),
        );
        let keyboard = menu_only_keyboard(state, &lang);
        reply_html(state, msg.chat.id, &text, Some(&keyboard)).await;
        return;
    }

    let waiting = send_waiting(
        state,
        msg.chat.id,
        &tf(
            state,
            &lang,
            "fav_unfav_querying",
            &[&actress_names.len().to_string()],
        ),
    )
    .await;

    let mut results: Vec<String> = Vec::new();
    for actress_name in &actress_names {
        let mut name = actress_name.clone();
        if !state.favorites.is_favorite(user.id, &name).await {
            let page = state.favorites.get_all_favorites(user.id).await;
            let matched = page
                .items
                .iter()
                .find(|fav| fuzzy_match(&name, &fav.actress_name))
                .map(|fav| fav.actress_name.clone());
            match matched {
                Some(found) => name = found,
                None => {
                    results.push(tf(state, &lang, "fav_not_found", &[&escape_html(&name)]));
                    continue;
                }
            }
        }

        let success = state.favorites.remove_favorite(user.id, &name).await;
        if success {
            results.push(tf(state, &lang, "fav_removed", &[&escape_html(&name)]));
            let _ = state
                .favorites
                .increment_stat("total_favorites_removed", 1)
                .await;
        } else {
            results.push(tf(
                state,
                &lang,
                "fav_remove_failed",
                &[&escape_html(&name)],
            ));
        }
    }

    let text = results.join("\n");
    let keyboard = favorites_menu_keyboard(state, &lang);
    edit_waiting(state, waiting.as_ref(), msg.chat.id, &text, Some(&keyboard)).await;
}

fn stored_extra(actress_data: Option<&Value>) -> Option<&serde_json::Map<String, Value>> {
    let data = actress_data?;
    let extra = data.as_object()?.get("extra_info")?;
    extra.as_object()
}

fn pick(live: &str, stored: &str) -> String {
    let live = live.trim();
    if !live.is_empty() {
        live.to_string()
    } else {
        stored.trim().to_string()
    }
}

struct FavCardData {
    cover: Option<Vec<u8>>,
    title: String,
    date: String,
    work_count: Option<i64>,
    extra_info: Option<WikiExtra>,
    work_id: String,
    aliases: Vec<String>,
    wiki_url: String,
    catalog_url: String,
}

async fn get_fav_card_data(state: &Arc<AppState>, star_name: &str) -> Option<FavCardData> {
    let profile = state.service.query_profile_async(star_name).await;
    if !profile.found {
        return None;
    }
    let mut data = FavCardData {
        cover: None,
        title: String::new(),
        date: String::new(),
        work_count: profile.work_count,
        extra_info: profile.extra_info.clone(),
        work_id: String::new(),
        aliases: profile.aliases.clone(),
        wiki_url: profile.wiki_url.as_deref().unwrap_or("").trim().to_string(),
        catalog_url: profile
            .catalog_url
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_string(),
    };
    let Some(work) = profile
        .latest_works
        .as_deref()
        .and_then(|works| works.first())
    else {
        return Some(data);
    };

    data.work_id = work.id.trim().to_string();
    data.title = work.title.trim().to_string();
    data.date = work.date.trim().to_string();
    let img_url = work.img.trim();
    if img_url.is_empty() {
        return Some(data);
    }
    data.cover = crate::util::perf::stage(
        "cover",
        state
            .cover_cache
            .get_or_download(img_url, &state.config.proxy_addr),
    )
    .await;
    Some(data)
}

fn stored_map_value<'a>(
    actress_data: Option<&'a Value>,
    stored: Option<&'a serde_json::Map<String, Value>>,
    key: &str,
) -> Option<&'a Value> {
    stored.and_then(|map| map.get(key)).or_else(|| {
        actress_data
            .and_then(Value::as_object)
            .and_then(|map| map.get(key))
    })
}

/// String field from the stored snapshot (`extra_info` map or a flat profile object).
fn stored_field<'a>(
    actress_data: Option<&'a Value>,
    stored: Option<&'a serde_json::Map<String, Value>>,
    key: &str,
) -> &'a str {
    stored_map_value(actress_data, stored, key)
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// Parse socials from `actress_data` saved when the favorite was added.
fn stored_socials(
    actress_data: Option<&Value>,
    stored: Option<&serde_json::Map<String, Value>>,
) -> Vec<SocialLink> {
    stored_map_value(actress_data, stored, "socials")
        .and_then(|value| serde_json::from_value::<Vec<SocialLink>>(value.clone()).ok())
        .unwrap_or_default()
}

fn stored_aliases(
    actress_data: Option<&Value>,
    stored: Option<&serde_json::Map<String, Value>>,
) -> Vec<String> {
    stored_map_value(actress_data, stored, "aliases")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn stored_url(
    actress_data: Option<&Value>,
    stored: Option<&serde_json::Map<String, Value>>,
    key: &str,
) -> String {
    stored_field(actress_data, stored, key).trim().to_string()
}

/// Live socials win; fall back to the snapshot stored with the favorite so cards stay
/// complete when the profile lookup fails.
fn card_socials(
    extra: &WikiExtra,
    actress_data: Option<&Value>,
    stored: Option<&serde_json::Map<String, Value>>,
) -> Vec<SocialLink> {
    if extra.socials.is_empty() {
        stored_socials(actress_data, stored)
    } else {
        extra.socials.clone()
    }
}

fn card_aliases(
    data: Option<&FavCardData>,
    extra: &WikiExtra,
    actress_data: Option<&Value>,
    stored: Option<&serde_json::Map<String, Value>>,
) -> Vec<String> {
    if let Some(data) = data
        && !data.aliases.is_empty()
    {
        return data.aliases.clone();
    }
    if !extra.aliases.is_empty() {
        return extra.aliases.clone();
    }
    stored_aliases(actress_data, stored)
}

fn card_related_links(
    data: Option<&FavCardData>,
    actress_data: Option<&Value>,
    stored: Option<&serde_json::Map<String, Value>>,
    translator: crate::formatters::ui::TranslateFn<'_>,
) -> Vec<(String, String)> {
    let wiki = data
        .map(|item| item.wiki_url.clone())
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| stored_url(actress_data, stored, "wiki_url"));
    let catalog = data
        .map(|item| item.catalog_url.clone())
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| stored_url(actress_data, stored, "catalog_url"));
    let mut links: Vec<(String, String)> = Vec::new();
    if let Some(url) = valid_http_url(&wiki) {
        links.push(("Wikipedia".to_string(), url));
    }
    if let Some(url) = valid_http_url(&catalog) {
        links.push((translator("fav_card_link_catalog", &[]), url));
    }
    links
}

async fn render_fav_card(
    state: &Arc<AppState>,
    q: Option<&CallbackQuery>,
    msg: &Message,
    user_id: i64,
    favorites: &[FavoriteEntry],
    total: usize,
    last_query_map: &HashMap<String, String>,
    page: i64,
    sort: &str,
    lang: &str,
    start_new: bool,
    undo_name: &str,
) {
    let sorted = sort_favorites(favorites, sort, last_query_map);
    if total == 0 {
        return;
    }
    let total = total.min(sorted.len());
    let page = page.clamp(1, total as i64);
    let fav = sorted[(page - 1) as usize].clone();

    let data = get_fav_card_data(state, &fav.actress_name).await;
    let empty_extra = WikiExtra::default();
    let extra = data
        .as_ref()
        .and_then(|item| item.extra_info.as_ref())
        .unwrap_or(&empty_extra);
    let stored = stored_extra(fav.actress_data.as_ref());
    let translator = make_translator(state, lang);

    let actress_data = fav.actress_data.as_ref();
    let info = FavCardInfo {
        birth_date: pick(
            &extra.birth_date,
            stored_field(actress_data, stored, "birth_date"),
        ),
        height: pick(&extra.height, stored_field(actress_data, stored, "height")),
        measurements: pick(
            &extra.measurements,
            stored_field(actress_data, stored, "measurements"),
        ),
        cup: pick(&extra.cup, stored_field(actress_data, stored, "cup")),
        birthplace: pick(
            &extra.birthplace,
            stored_field(actress_data, stored, "birthplace"),
        ),
        blood_type: pick(
            &extra.blood_type,
            stored_field(actress_data, stored, "blood_type"),
        ),
        debut: pick(&extra.debut, stored_field(actress_data, stored, "debut")),
        active_years: pick(
            &extra.active_years,
            stored_field(actress_data, stored, "active_years"),
        ),
        aliases: card_aliases(data.as_ref(), extra, actress_data, stored),
        work_count: data.as_ref().and_then(|item| item.work_count),
        latest_work_id: data
            .as_ref()
            .map(|item| item.work_id.clone())
            .unwrap_or_default(),
        latest_work_title: data
            .as_ref()
            .map(|item| item.title.clone())
            .unwrap_or_default(),
        latest_work_date: data
            .as_ref()
            .map(|item| item.date.clone())
            .unwrap_or_default(),
        nickname: pick(
            &extra.nickname,
            stored_field(actress_data, stored, "nickname"),
        ),
        agency: pick(&extra.agency, stored_field(actress_data, stored, "agency")),
        hobby: pick(&extra.hobby, stored_field(actress_data, stored, "hobby")),
        socials: card_socials(extra, actress_data, stored),
        related_links: card_related_links(data.as_ref(), actress_data, stored, &translator),
    };

    let today = timefmt::now_local_date();
    let (caption, mut keyboard) = render_favorite_card(
        &fav,
        page as usize,
        total,
        Some(&info),
        sort,
        last_query_map,
        today,
        &state.callback,
        &translator,
    );

    if !undo_name.is_empty() {
        let mut rows = keyboard.inline_keyboard;
        rows.push(vec![InlineKeyboardButton::callback(
            translator("fav_undo_btn", &[]),
            state
                .callback
                .act_callback_data("undofav", &format!("{undo_name}|{sort}")),
        )]);
        keyboard = InlineKeyboardMarkup::new(rows);
    }

    let cover = data
        .and_then(|item| item.cover)
        .filter(|_| favorite_card_caption_fits(&caption));
    let q_data = q.and_then(|item| item.data.as_deref()).unwrap_or("");
    match cover {
        Some(bytes) => {
            let photo = PhotoInput::Bytes(bytes);
            let result = if start_new {
                state
                    .activity
                    .send_replace(
                        &state.telegram,
                        msg,
                        user_id,
                        SessionForm::Photo,
                        &caption,
                        Some(&photo),
                        Some(&keyboard),
                    )
                    .await
            } else {
                state
                    .activity
                    .show_photo(
                        &state.telegram,
                        q_data,
                        msg,
                        user_id,
                        &photo,
                        &caption,
                        Some(&keyboard),
                        false,
                    )
                    .await
            };
            if let Err(err) = result {
                tracing::error!("渲染收藏照片卡片失败: {err}");
            }
        }
        None => {
            let result = if start_new {
                state
                    .activity
                    .send_replace(
                        &state.telegram,
                        msg,
                        user_id,
                        SessionForm::Text,
                        &caption,
                        None,
                        Some(&keyboard),
                    )
                    .await
            } else {
                state
                    .activity
                    .show_text(
                        &state.telegram,
                        q_data,
                        msg,
                        user_id,
                        &caption,
                        Some(&keyboard),
                        false,
                    )
                    .await
            };
            if let Err(err) = result {
                tracing::error!("渲染收藏文本卡片失败: {err}");
            }
        }
    }
}

pub async fn my_favorites_cmd(
    state: &Arc<AppState>,
    update: &Update,
    msg: &Message,
    args: &[String],
) {
    if !deny_command(state, msg, update).await {
        return;
    }
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;

    let sort = args
        .first()
        .map(|arg| arg.to_lowercase())
        .filter(|lowered| matches!(lowered.as_str(), "date" | "name" | "recent"))
        .unwrap_or_else(|| "date".to_string());

    // `/myfav` opens the favorites index (catalogue) page 1.
    let favorites = state.favorites.get_all_favorites(user.id).await;
    if favorites.items.is_empty() {
        let kb = empty_favorites_markup(state, &lang);
        let text = tagged(state, &lang, "tag_favorites", &t(state, &lang, "fav_empty"));
        if let Err(err) = state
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
            tracing::error!("渲染空收藏失败: {err}");
        }
        return;
    }
    let last_query_map = state.favorites.get_last_query_time_map(user.id).await;
    let sorted = sort_favorites(&favorites.items, &sort, &last_query_map);
    let translator = make_translator(state, &lang);
    let (text, _, keyboard) = format_favorites_index(&sorted, 1, &sort, &translator);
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
        tracing::error!("渲染收藏目录失败: {err}");
    }
}

async fn send_latest_batch(
    state: &Arc<AppState>,
    chat_id: i64,
    works: &[(String, MergedWork)],
    actress_by_id: &HashMap<String, String>,
    translator: crate::formatters::ui::TranslateFn<'_>,
) -> bool {
    let models: Vec<MergedWork> = works.iter().map(|(_, work)| work.clone()).collect();
    let sent = crate::handlers::search::send_works_media_group(
        state,
        chat_id,
        &models,
        translator,
        Some(actress_by_id),
    )
    .await;
    !sent.is_empty()
}

fn latest_text_line(
    actress_name: &str,
    work: &MergedWork,
    translator: crate::formatters::ui::TranslateFn<'_>,
) -> Vec<String> {
    let unknown_actress = translator("fav_unknown_actress", &[]);
    let unknown_date = translator("fav_unknown_date", &[]);
    let actress = if actress_name.is_empty() {
        unknown_actress.clone()
    } else {
        actress_name.to_string()
    };
    let av_id = if work.id.is_empty() {
        unknown_actress
    } else {
        work.id.clone()
    };
    let av_date = if work.date.is_empty() {
        unknown_date.clone()
    } else {
        work.date.clone()
    };
    let title = take_chars(work.title.trim(), 60);
    let mut lines = vec![format!("<b>{}</b>", escape_html(&actress))];
    if !title.is_empty() {
        lines.push(format!("<b>{}</b>", escape_html(&title)));
    }
    let mut meta = vec![format!("<code>{}</code>", escape_html(&av_id))];
    if av_date != unknown_date {
        meta.push(format!("<i>{}</i>", escape_html(&av_date)));
    }
    lines.push(meta.join("  "));
    lines.push(String::new());
    lines
}

async fn run_favorites_latest(
    state: &Arc<AppState>,
    msg: &Message,
    lang: &str,
    favorites: Vec<crate::models::FavoriteEntry>,
    waiting: Option<&Message>,
) {
    // Best-effort typing feedback while the favorites' latest works are fetched.
    let _ = state.telegram.send_chat_action(msg.chat.id, "typing").await;
    let names: Vec<String> = favorites
        .iter()
        .map(|fav| fav.actress_name.clone())
        .collect();
    let results = stream::iter(names.into_iter().map(|actress_name| {
        let state = Arc::clone(state);
        async move {
            let mut works: Vec<(String, MergedWork)> = Vec::new();
            let profile = match AssertUnwindSafe(state.service.query_profile_async(&actress_name))
                .catch_unwind()
                .await
            {
                Ok(profile) => profile,
                Err(_) => {
                    tracing::warn!("查询收藏女优最新作品失败: {actress_name}");
                    return Vec::new();
                }
            };
            if profile.found
                && let Some(latest) = profile.latest_works
            {
                for work in latest.into_iter().take(2) {
                    works.push((actress_name.clone(), work));
                }
            }
            works
        }
    }))
    .buffered(5)
    .collect::<Vec<Vec<(String, MergedWork)>>>()
    .await;

    let mut all_works: Vec<(String, MergedWork)> = results.into_iter().flatten().collect();
    all_works.sort_by(|a, b| b.1.date.cmp(&a.1.date));

    if all_works.is_empty() {
        let text = tagged(
            state,
            lang,
            "tag_favlatest",
            &t(state, lang, "fav_latest_empty"),
        );
        let keyboard = fav_latest_keyboard(state, lang);
        edit_waiting(state, waiting, msg.chat.id, &text, Some(&keyboard)).await;
        return;
    }

    if let Some(waiting) = waiting {
        let _ = state
            .telegram
            .delete_message(waiting.chat.id, waiting.message_id)
            .await;
    }

    let mut actress_by_id: HashMap<String, String> = HashMap::new();
    for (actress_name, work) in &all_works {
        if !work.id.is_empty() {
            actress_by_id
                .entry(work.id.clone())
                .or_insert_with(|| actress_name.clone());
        }
    }

    let coverless: Vec<(String, MergedWork)> = all_works
        .iter()
        .filter(|(_, work)| work.img.trim().is_empty() || work.id.trim().is_empty())
        .cloned()
        .collect();

    let translator = make_translator(state, lang);
    let mut sent_any = false;
    for chunk in all_works.chunks(BATCH_SIZE) {
        if send_latest_batch(state, msg.chat.id, chunk, &actress_by_id, &translator).await {
            sent_any = true;
        }
    }

    let title = format!("<b>{}</b>", translator("tag_favlatest", &[]));
    if sent_any && !coverless.is_empty() {
        let mut lines = vec![title.clone(), String::new()];
        for (actress_name, work) in &coverless {
            lines.extend(latest_text_line(actress_name, work, &translator));
        }
        reply_html(state, msg.chat.id, &lines.join("\n"), None).await;
    }

    if !sent_any {
        let mut index = 0usize;
        for chunk in all_works.chunks(BATCH_SIZE) {
            let mut lines = vec![title.clone(), String::new()];
            for (actress_name, work) in chunk {
                lines.extend(latest_text_line(actress_name, work, &translator));
            }
            index += chunk.len();
            if index < all_works.len() {
                lines.push(translator(
                    "fav_more_works",
                    &[&(all_works.len() - index).to_string()],
                ));
            }
            reply_html(state, msg.chat.id, &lines.join("\n"), None).await;
        }
    }

    // Always close with a navigable footer, even when every work was coverless and
    // rendered as text above.
    let footer = tagged(
        state,
        lang,
        "tag_favlatest",
        &tf(
            state,
            lang,
            "fav_latest_done",
            &[&all_works.len().to_string()],
        ),
    );
    let keyboard = fav_latest_keyboard(state, lang);
    reply_html(state, msg.chat.id, &footer, Some(&keyboard)).await;
}

pub async fn favorites_latest_cmd(
    state: &Arc<AppState>,
    update: &Update,
    msg: &Message,
    _args: &[String],
) {
    if !deny_command(state, msg, update).await {
        return;
    }
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;

    let favorites = state
        .favorites
        .get_favorites(user.id, FAVORITES_LATEST_LIMIT, None)
        .await
        .items;
    if favorites.is_empty() {
        let kb = empty_favorites_markup(state, &lang);
        let text = tagged(state, &lang, "tag_favorites", &t(state, &lang, "fav_empty"));
        reply_html(state, msg.chat.id, &text, Some(&kb)).await;
        return;
    }

    let waiting = send_waiting(
        state,
        msg.chat.id,
        &tf(
            state,
            &lang,
            "fav_latest_querying",
            &[&favorites.len().to_string()],
        ),
    )
    .await;

    let result = AssertUnwindSafe(run_favorites_latest(
        state,
        msg,
        &lang,
        favorites,
        waiting.as_ref(),
    ))
    .catch_unwind()
    .await;
    if result.is_err() {
        tracing::error!("favorites latest works query failed");
        let text = tagged(
            state,
            &lang,
            "tag_favlatest",
            &t(state, &lang, "fav_latest_failed"),
        );
        let keyboard = fav_latest_keyboard(state, &lang);
        edit_waiting(state, waiting.as_ref(), msg.chat.id, &text, Some(&keyboard)).await;
    }
}

pub async fn export_favorites_cmd(
    state: &Arc<AppState>,
    update: &Update,
    msg: &Message,
    _args: &[String],
) {
    if !deny_command(state, msg, update).await {
        return;
    }
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let data = state.favorites.export_favorites(user.id).await;
    let Some(data) = data else {
        let text = tagged(
            state,
            &lang,
            "tag_favorites",
            &t(state, &lang, "fav_export_empty"),
        );
        let keyboard = menu_only_keyboard(state, &lang);
        reply_html(state, msg.chat.id, &text, Some(&keyboard)).await;
        return;
    };
    let count = data.matches("actress_name").count();
    let caption = tf(state, &lang, "fav_exported", &[&count.to_string()]);
    let filename = format!("favorites_{}.json", user.id);
    if let Err(err) = state
        .telegram
        .send_document(msg.chat.id, &filename, data.into_bytes(), Some(&caption))
        .await
    {
        tracing::error!("导出收藏失败: {err}");
    }
}

pub async fn favquery_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
) {
    if !deny_callback(state, update, q).await {
        return;
    }
    answer_callback(state, q, None, false).await;
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let parts: Vec<&str> = payload.split('|').collect();
    let star_name = parts[0];
    let mut back_nav: Option<String> = None;
    if parts.len() > 1 && parts[1].starts_with("src=") {
        back_nav = Some(parts[1]["src=".len()..].to_string());
    } else if parts.len() == 3 && parts[2].chars().all(|ch| ch.is_ascii_digit()) {
        back_nav = Some(crate::util::nav::encode_nav(
            "rank",
            &[("page", parts[2]), ("limit", parts[1])],
        ));
    } else if parts.len() == 3 {
        back_nav = Some(crate::util::nav::encode_nav(
            "favlist",
            &[("page", parts[1]), ("sort", parts[2])],
        ));
    } else if parts.len() == 2 {
        back_nav = Some(crate::util::nav::encode_nav("hist", &[("page", parts[1])]));
    }
    let user_id = update.effective_user().map(|user| user.id);
    crate::handlers::search::run_search_reply(
        state,
        msg,
        star_name,
        user_id,
        Some(q),
        back_nav.as_deref(),
        false,
    )
    .await;
}

async fn update_favorite_keyboard(
    state: &Arc<AppState>,
    q: &CallbackQuery,
    is_favorited: bool,
    actress_name: &str,
    lang: &str,
    undo: bool,
) {
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let label_key = if is_favorited {
        "profile_favorited"
    } else {
        "profile_favorite"
    };
    let action = if is_favorited { "unfavnow" } else { "favnow" };
    // Both states keep the success style: adding is positive, "已收藏" is the
    // active state whose tap removes the favorite.
    let favorite_button = InlineKeyboardButton::callback(
        t(state, lang, label_key),
        state.callback.act_callback_data(action, actress_name),
    )
    .with_style("success");
    let current = msg.reply_markup.as_ref();
    let mut rows: Vec<Vec<InlineKeyboardButton>> = if let Some(markup) = current {
        let mut rows = Vec::new();
        for row in &markup.inline_keyboard {
            let has_undo = row.iter().any(|button| {
                button
                    .callback_data
                    .as_deref()
                    .map(|data| data.starts_with("act:undofav:"))
                    .unwrap_or(false)
            });
            if has_undo {
                continue;
            }
            let new_row = row
                .iter()
                .map(|button| {
                    let is_fav_button = button
                        .callback_data
                        .as_deref()
                        .map(|data| {
                            data.starts_with("act:favnow:") || data.starts_with("act:unfavnow:")
                        })
                        .unwrap_or(false);
                    if is_fav_button {
                        favorite_button.clone()
                    } else if button
                        .callback_data
                        .as_deref()
                        .is_some_and(|data| data.starts_with("act:works:"))
                    {
                        // Telegram may echo a markup without styles; keep the
                        // profile card's 「最新作品」 button as the primary action.
                        button.clone().with_style("primary")
                    } else {
                        button.clone()
                    }
                })
                .collect();
            rows.push(new_row);
        }
        rows
    } else {
        vec![vec![
            favorite_button.clone(),
            InlineKeyboardButton::callback(
                t(state, lang, "profile_latest_works_btn"),
                state.callback.act_callback_data("works", actress_name),
            )
            .with_style("primary"),
        ]]
    };
    if undo {
        rows.push(vec![InlineKeyboardButton::callback(
            t(state, lang, "fav_undo_btn"),
            state.callback.act_callback_data("undofav", actress_name),
        )]);
    }
    let keyboard = InlineKeyboardMarkup::new(rows);
    if let Err(err) = state
        .telegram
        .edit_message_reply_markup(msg.chat.id, msg.message_id, Some(&keyboard))
        .await
    {
        tracing::debug!("更新收藏按钮失败: {err}");
    }
}

pub async fn favnow_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
) {
    if !deny_callback(state, update, q).await {
        return;
    }
    let star_name = payload.split('|').next().unwrap_or(payload);
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let _ = state
        .favorites
        .sync_user(
            user.id,
            user.username.as_deref(),
            Some(user.first_name.as_str()),
            user.last_name.as_deref(),
        )
        .await;
    let already = state.favorites.is_favorite(user.id, star_name).await;
    let added = if already {
        true
    } else {
        state
            .favorites
            .add_favorite(user.id, star_name, None, None)
            .await
    };
    if added {
        let toast = tf(state, &lang, "fav_added_toast", &[star_name]);
        answer_callback(state, q, Some(&toast), false).await;
        update_favorite_keyboard(state, q, true, star_name, &lang, false).await;
    } else {
        let alert = t(state, &lang, "fav_add_failed_alert");
        answer_callback(state, q, Some(&alert), true).await;
    }
}

async fn rerender_fav_after_unfav(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    page: i64,
    sort: &str,
    lang: &str,
    removed_name: &str,
) {
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let Some(user) = update.effective_user() else {
        return;
    };
    let page_data = state.favorites.get_all_favorites(user.id).await;
    let favorites = page_data.items;
    let total = page_data.total.max(0) as usize;
    if favorites.is_empty() || total == 0 {
        let kb = empty_favorites_markup(state, lang);
        let q_data = q.data.as_deref().unwrap_or("");
        let text = tagged(state, lang, "tag_favorites", &t(state, lang, "fav_empty"));
        if let Err(err) = state
            .activity
            .show_text(
                &state.telegram,
                q_data,
                msg,
                user.id,
                &text,
                Some(&kb),
                false,
            )
            .await
        {
            tracing::error!("渲染空收藏失败: {err}");
        }
        return;
    }
    let last_query_map = state.favorites.get_last_query_time_map(user.id).await;
    let new_page = page.min(total as i64);
    render_fav_card(
        state,
        Some(q),
        msg,
        user.id,
        &favorites,
        total,
        &last_query_map,
        new_page,
        sort,
        lang,
        false,
        removed_name,
    )
    .await;
}

pub async fn unfavnow_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
) {
    if !deny_callback(state, update, q).await {
        return;
    }
    let parts: Vec<&str> = payload.split('|').collect();
    let star_name = parts[0];
    let fav_nav: Option<(i64, String)> = if parts.len() == 3
        && !parts[1].is_empty()
        && parts[1].chars().all(|ch| ch.is_ascii_digit())
    {
        parts[1]
            .parse::<i64>()
            .ok()
            .map(|page| (page, parts[2].to_string()))
    } else {
        None
    };
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;

    if state.favorites.is_favorite(user.id, star_name).await
        && !state.favorites.remove_favorite(user.id, star_name).await
    {
        let alert = t(state, &lang, "fav_remove_failed_alert");
        answer_callback(state, q, Some(&alert), true).await;
        return;
    }

    let toast = tf(state, &lang, "fav_removed_toast", &[star_name]);
    answer_callback(state, q, Some(&toast), false).await;

    if let Some((page, sort)) = fav_nav {
        rerender_fav_after_unfav(state, update, q, page, &sort, &lang, star_name).await;
    } else {
        update_favorite_keyboard(state, q, false, star_name, &lang, true).await;
    }
}

pub async fn undo_favorite_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
) {
    if !deny_callback(state, update, q).await {
        return;
    }
    let parts: Vec<&str> = payload.split('|').collect();
    let star_name = parts[0];
    let sort = if parts.len() > 1 && matches!(parts[1], "date" | "name" | "recent") {
        parts[1].to_string()
    } else {
        String::new()
    };
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;

    let ok = state
        .favorites
        .add_favorite(user.id, star_name, None, None)
        .await;
    if !ok {
        let alert = t(state, &lang, "fav_add_failed_alert");
        answer_callback(state, q, Some(&alert), true).await;
        return;
    }
    let toast = tf(state, &lang, "fav_added_toast", &[star_name]);
    answer_callback(state, q, Some(&toast), false).await;

    if sort.is_empty() {
        update_favorite_keyboard(state, q, true, star_name, &lang, false).await;
        return;
    }

    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let page_data = state.favorites.get_all_favorites(user.id).await;
    let favorites = page_data.items;
    let total = page_data.total.max(0) as usize;
    if favorites.is_empty() || total == 0 {
        return;
    }
    let last_query_map = state.favorites.get_last_query_time_map(user.id).await;
    let sorted = sort_favorites(&favorites, &sort, &last_query_map);
    let position = sorted
        .iter()
        .position(|fav| fav.actress_name == star_name)
        .map(|index| (index + 1) as i64)
        .unwrap_or(1);
    render_fav_card(
        state,
        Some(q),
        msg,
        user.id,
        &favorites,
        total,
        &last_query_map,
        position,
        &sort,
        &lang,
        false,
        "",
    )
    .await;
}

pub async fn favlist_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    page: i64,
    sort: &str,
) {
    if !deny_callback(state, update, q).await {
        return;
    }
    answer_callback(state, q, None, false).await;
    let Some(user) = update.effective_user() else {
        return;
    };
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let page_data = state.favorites.get_all_favorites(user.id).await;
    let favorites = page_data.items;
    let total = page_data.total.max(0) as usize;
    if favorites.is_empty() || total == 0 {
        let kb = empty_favorites_markup(state, &lang);
        let q_data = q.data.as_deref().unwrap_or("");
        let text = tagged(state, &lang, "tag_favorites", &t(state, &lang, "fav_empty"));
        if let Err(err) = state
            .activity
            .show_text(
                &state.telegram,
                q_data,
                msg,
                user.id,
                &text,
                Some(&kb),
                false,
            )
            .await
        {
            tracing::error!("渲染空收藏失败: {err}");
        }
        return;
    }
    let last_query_map = state.favorites.get_last_query_time_map(user.id).await;
    render_fav_card(
        state,
        Some(q),
        msg,
        user.id,
        &favorites,
        total,
        &last_query_map,
        page,
        sort,
        &lang,
        false,
        "",
    )
    .await;
}

/// `/myfav` & `nav:page:favindex:page:N:sort:X`: plain-HTML favorites catalogue.
/// The old `favlist` callback stays the card carousel; this page lists every
/// favorite (no 200-row truncation) with copyable `<code>` names and a number
/// grid whose buttons open the matching `favlist` card at the global position.
pub async fn favindex_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    page: i64,
    sort: &str,
) {
    if !deny_callback(state, update, q).await {
        return;
    }
    answer_callback(state, q, None, false).await;
    let Some(user) = update.effective_user() else {
        return;
    };
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let q_data = q.data.as_deref().unwrap_or("");
    render_fav_index(state, user.id, q_data, msg, page, sort, &lang).await;
}

async fn render_fav_index(
    state: &Arc<AppState>,
    user_id: i64,
    q_data: &str,
    msg: &Message,
    page: i64,
    sort: &str,
    lang: &str,
) {
    let page_data = state.favorites.get_all_favorites(user_id).await;
    let total = page_data.total.max(0) as usize;
    if page_data.items.is_empty() || total == 0 {
        let kb = empty_favorites_markup(state, lang);
        let text = tagged(state, lang, "tag_favorites", &t(state, lang, "fav_empty"));
        if let Err(err) = state
            .activity
            .show_text(
                &state.telegram,
                q_data,
                msg,
                user_id,
                &text,
                Some(&kb),
                false,
            )
            .await
        {
            tracing::error!("渲染空收藏失败: {err}");
        }
        return;
    }
    let last_query_map = state.favorites.get_last_query_time_map(user_id).await;
    let sorted = sort_favorites(&page_data.items, sort, &last_query_map);
    let page = page.clamp(1, fav_total_pages(total) as i64) as usize;
    let translator = make_translator(state, lang);
    let (text, _, keyboard) = format_favorites_index(&sorted, page, sort, &translator);
    if let Err(err) = state
        .activity
        .show_text(
            &state.telegram,
            q_data,
            msg,
            user_id,
            &text,
            Some(&keyboard),
            false,
        )
        .await
    {
        tracing::error!("渲染收藏目录失败: {err}");
    }
}

/// `hub:favsearch`: ask for a keyword (Rich prompt) and arm the per-user pending
/// state. Users without favorites go straight to the empty view.
pub async fn fav_search_start(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) {
    if !deny_callback(state, update, q).await {
        return;
    }
    answer_callback(state, q, None, false).await;
    let Some(user) = update.effective_user() else {
        return;
    };
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    let page = state.favorites.get_favorites(user.id, 1, None).await;
    if page.total <= 0 || page.items.is_empty() {
        let kb = empty_favorites_markup(state, &lang);
        let text = tagged(state, &lang, "tag_favorites", &t(state, &lang, "fav_empty"));
        let q_data = q.data.as_deref().unwrap_or("");
        if let Err(err) = state
            .activity
            .show_text(
                &state.telegram,
                q_data,
                msg,
                user.id,
                &text,
                Some(&kb),
                false,
            )
            .await
        {
            tracing::error!("渲染空收藏失败: {err}");
        }
        return;
    }
    set_pending_fav_search(user.id, msg.chat.id);
    let (text, keyboard) =
        format_fav_search_prompt(page.total.max(0) as usize, &make_translator(state, &lang));
    if let Err(err) = state
        .activity
        .show_rich(
            &state.telegram,
            q.data.as_deref().unwrap_or(""),
            msg,
            user.id,
            &text,
            Some(&keyboard),
            false,
        )
        .await
    {
        tracing::error!("渲染收藏搜索提示失败: {err}");
    }
}

/// `hub:favsearchcancel`: drop the pending keyword prompt and return to the
/// favorites index page 1 (date sort).
pub async fn fav_search_cancel(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) {
    if !deny_callback(state, update, q).await {
        return;
    }
    answer_callback(state, q, None, false).await;
    let Some(user) = update.effective_user() else {
        return;
    };
    clear_fav_search(user.id);
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    render_fav_index(
        state,
        user.id,
        q.data.as_deref().unwrap_or(""),
        msg,
        1,
        "date",
        &lang,
    )
    .await;
}

async fn render_fav_search_results_message(
    state: &Arc<AppState>,
    user_id: i64,
    q_data: &str,
    msg: &Message,
    query_display: &str,
    page: i64,
    lang: &str,
) {
    // Always search the complete, date-sorted favorites list so every result's
    // global position matches the card the number button opens.
    let page_data = state.favorites.get_all_favorites(user_id).await;
    if page_data.items.is_empty() {
        let kb = empty_favorites_markup(state, lang);
        let text = tagged(state, lang, "tag_favorites", &t(state, lang, "fav_empty"));
        if let Err(err) = state
            .activity
            .show_text(
                &state.telegram,
                q_data,
                msg,
                user_id,
                &text,
                Some(&kb),
                false,
            )
            .await
        {
            tracing::error!("渲染空收藏失败: {err}");
        }
        return;
    }
    let last_query_map = state.favorites.get_last_query_time_map(user_id).await;
    let sorted = sort_favorites(&page_data.items, "date", &last_query_map);
    // The number buttons open `favlist` pages, which are sorted by `date` and
    // derive the global position from that same sorted list, so the visible
    // positions match the `date` order; matches are taken in that order.
    let matches = filter_favorites_local(&sorted, query_display);
    let translator = make_translator(state, lang);
    let signed = |prefix: &str, payload: &str| state.callback.act_callback_data(prefix, payload);
    let page = page.max(1) as usize;
    let (text, _, keyboard) =
        format_fav_search_results(query_display, &matches, page, "date", &signed, &translator);
    if let Err(err) = state
        .activity
        .show_text(
            &state.telegram,
            q_data,
            msg,
            user_id,
            &text,
            Some(&keyboard),
            false,
        )
        .await
    {
        tracing::error!("渲染收藏搜索结果失败: {err}");
    }
}

/// Free-text hook called before rank numbers / AV codes / global search in
/// `handlers::search::on_text`. Returns `true` when the text was consumed as a
/// local favorites search keyword (no network, no query history, no stats).
pub async fn handle_fav_search_text(
    state: &Arc<AppState>,
    update: &Update,
    msg: &Message,
    user_id: i64,
) -> bool {
    if !is_allowed(update, &state.config.allowed_user_ids) {
        return false;
    }
    let Some(raw) = msg.text.as_deref() else {
        return false;
    };
    let Some((display, _needle)) = normalize_fav_search_keyword(raw) else {
        // An empty keyword never consumes the pending prompt.
        return false;
    };
    if !take_pending_fav_search(user_id, msg.chat.id) {
        return false;
    }
    let lang = lang_for_update(state, update).await;
    tracing::debug!(user_id, "local favorites search keyword consumed");
    render_fav_search_results_message(state, user_id, "", msg, &display, 1, &lang).await;
    true
}

/// `act:favfind:<query>|<page>`: reuse the signed result page callback.
pub async fn fav_find_page_action(
    state: &Arc<AppState>,
    update: &Update,
    q: &CallbackQuery,
    payload: &str,
) {
    if !deny_callback(state, update, q).await {
        return;
    }
    answer_callback(state, q, None, false).await;
    let Some(user) = update.effective_user() else {
        return;
    };
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    let Some((raw_query, raw_page)) = payload.rsplit_once('|') else {
        return;
    };
    let page = raw_page.trim().parse::<i64>().unwrap_or(1).max(1);
    let Some((display, _needle)) = normalize_fav_search_keyword(raw_query) else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    render_fav_search_results_message(
        state,
        user.id,
        q.data.as_deref().unwrap_or(""),
        msg,
        &display,
        page,
        &lang,
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BotConfig;

    fn tf(key: &str, args: &[&str]) -> String {
        if args.is_empty() {
            key.to_string()
        } else {
            format!("{key}:{}", args.join("/"))
        }
    }

    /// Mock Telegram API that records each method and its JSON body.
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
                    calls.lock().push((method, body.clone()));
                    let response = serde_json::json!({
                        "ok": true,
                        "result": {
                            "message_id": body.get("message_id").and_then(Value::as_i64).unwrap_or(1),
                            "chat": {"id": 7, "type": "private"}
                        }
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
        let dir = tempfile::tempdir().unwrap();
        let cfg = BotConfig::test_default(dir.path().join("f.db").to_string_lossy().into_owned());
        let base = AppState::new_for_test(cfg).await.unwrap();
        let telegram = crate::telegram::TelegramClient::new("test-token", "")
            .unwrap()
            .with_base_url(mock.base_url.clone());
        let state = Arc::new(AppState {
            config: base.config.clone(),
            service: base.service.clone(),
            favorites: base.favorites.clone(),
            search_cache: base.search_cache.clone(),
            callback: base.callback.clone(),
            telegram,
            activity: base.activity.clone(),
            cover_cache: base.cover_cache.clone(),
            start_time: base.start_time,
            start_unix: base.start_unix,
        });
        (state, dir)
    }

    fn callback_query_with_markup(markup: Option<InlineKeyboardMarkup>) -> CallbackQuery {
        CallbackQuery {
            id: "cb-1".to_string(),
            from: crate::telegram::User {
                id: 1001,
                first_name: "T".to_string(),
                ..Default::default()
            },
            message: Some(Message {
                message_id: 42,
                chat: crate::telegram::Chat {
                    id: 7,
                    chat_type: "private".to_string(),
                    ..Default::default()
                },
                reply_markup: markup,
                ..Default::default()
            }),
            data: Some("act:update".to_string()),
        }
    }

    fn legacy_profile_keyboard(state: &Arc<AppState>) -> InlineKeyboardMarkup {
        InlineKeyboardMarkup::new(vec![
            vec![
                InlineKeyboardButton::callback(
                    "收藏",
                    state.callback.act_callback_data("favnow", "三上悠亜"),
                ),
                InlineKeyboardButton::callback(
                    "最新作品",
                    state.callback.act_callback_data("works", "三上悠亜"),
                ),
            ],
            vec![
                InlineKeyboardButton::callback("返回", "nav:page:hist:page:1"),
                InlineKeyboardButton::callback("主菜单", "nav:page:menu"),
            ],
        ])
    }

    async fn edited_rows(mock: &Mock) -> Vec<Vec<InlineKeyboardButton>> {
        let calls = mock.calls.lock().clone();
        assert_eq!(calls.len(), 1, "calls={calls:?}");
        assert_eq!(calls[0].0, "editMessageReplyMarkup");
        assert_eq!(calls[0].1["message_id"], serde_json::json!(42));
        serde_json::from_value::<InlineKeyboardMarkup>(calls[0].1["reply_markup"].clone())
            .expect("reply_markup deserializes")
            .inline_keyboard
    }

    #[tokio::test]
    async fn update_favorite_keyboard_restores_styles_on_legacy_markup() {
        let mock = start_mock().await;
        let (state, _) = mock_state(&mock).await;

        // Not favorited yet: 收藏 (success) + 最新作品 (primary), others default.
        let legacy = legacy_profile_keyboard(&state);
        let q = callback_query_with_markup(Some(legacy.clone()));
        update_favorite_keyboard(&state, &q, false, "三上悠亜", "zh_CN", false).await;
        let rows = edited_rows(&mock).await;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].len(), 2);
        assert_eq!(rows[0][0].text, "⭐ 收藏");
        assert!(
            rows[0][0]
                .callback_data
                .as_deref()
                .unwrap()
                .starts_with("act:favnow:")
        );
        assert_eq!(rows[0][0].style.as_deref(), Some("success"));
        assert!(
            rows[0][1]
                .callback_data
                .as_deref()
                .unwrap()
                .starts_with("act:works:")
        );
        assert_eq!(rows[0][1].style.as_deref(), Some("primary"));
        assert!(rows[1].iter().all(|button| button.style.is_none()));

        // Already favorited: 已收藏 keeps success, 最新作品 keeps primary.
        mock.calls.lock().clear();
        let q = callback_query_with_markup(Some(legacy));
        update_favorite_keyboard(&state, &q, true, "三上悠亜", "zh_CN", false).await;
        let rows = edited_rows(&mock).await;
        assert_eq!(rows[0][0].text, "✅ 已收藏");
        assert!(
            rows[0][0]
                .callback_data
                .as_deref()
                .unwrap()
                .starts_with("act:unfavnow:")
        );
        assert_eq!(rows[0][0].style.as_deref(), Some("success"));
        assert_eq!(rows[0][1].style.as_deref(), Some("primary"));
        assert!(rows[1].iter().all(|button| button.style.is_none()));

        // No reply_markup fallback: 收藏/已收藏 success + 最新作品 primary.
        for (is_favorited, expected_label) in [(false, "⭐ 收藏"), (true, "✅ 已收藏")] {
            mock.calls.lock().clear();
            let q = callback_query_with_markup(None);
            update_favorite_keyboard(&state, &q, is_favorited, "三上悠亜", "zh_CN", false).await;
            let rows = edited_rows(&mock).await;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].len(), 2);
            assert_eq!(rows[0][0].text, expected_label);
            assert_eq!(rows[0][0].style.as_deref(), Some("success"));
            assert_eq!(rows[0][1].text, "🎬 最新作品");
            assert!(
                rows[0][1]
                    .callback_data
                    .as_deref()
                    .unwrap()
                    .starts_with("act:works:")
            );
            assert_eq!(rows[0][1].style.as_deref(), Some("primary"));
        }
    }

    #[test]
    fn favorites_latest_keyboard_rows_and_callbacks() {
        let kb = build_fav_latest_keyboard("Refresh", "← Collection", "Menu");
        assert_eq!(kb.inline_keyboard.len(), 2);
        let first_row: Vec<(&str, Option<&str>)> = kb.inline_keyboard[0]
            .iter()
            .map(|button| (button.text.as_str(), button.callback_data.as_deref()))
            .collect();
        assert_eq!(
            first_row,
            vec![
                ("Refresh", Some("hub:favlatest")),
                ("← Collection", Some("hub:collection")),
            ]
        );
        assert_eq!(kb.inline_keyboard[1].len(), 1);
        assert_eq!(kb.inline_keyboard[1][0].text, "Menu");
        assert_eq!(
            kb.inline_keyboard[1][0].callback_data.as_deref(),
            Some("nav:page:menu")
        );
        assert!(kb.inline_keyboard.iter().flatten().all(|b| b.url.is_none()));
    }

    #[test]
    fn card_helpers_prefer_live_data_and_fall_back_to_stored_snapshot() {
        let snapshot = serde_json::json!({
            "extra_info": {
                "nickname": "Snap Nick",
                "socials": [
                    {"label": "X", "url": "https://x.com/snap"},
                    {"label": "Bad", "url": "javascript:alert(1)"}
                ],
                "aliases": ["Snap Alias", "  ", 3],
                "wiki_url": "https://wiki.example/snap",
                "catalog_url": "javascript:alert(1)"
            }
        });
        let stored = stored_extra(Some(&snapshot));
        assert_eq!(
            stored_socials(Some(&snapshot), stored),
            vec![
                SocialLink {
                    label: "X".to_string(),
                    url: "https://x.com/snap".to_string(),
                },
                SocialLink {
                    label: "Bad".to_string(),
                    url: "javascript:alert(1)".to_string(),
                },
            ]
        );
        assert_eq!(
            stored_aliases(Some(&snapshot), stored),
            vec!["Snap Alias".to_string()]
        );
        assert_eq!(
            stored_url(Some(&snapshot), stored, "wiki_url"),
            "https://wiki.example/snap"
        );

        // Flat `actress_data` without the `extra_info` wrapper also works.
        let flat = serde_json::json!({
            "nickname": "Flat Nick",
            "socials": [{"label": "Instagram", "url": "https://instagram.com/flat"}],
            "aliases": ["Flat Alias"]
        });
        assert!(stored_extra(Some(&flat)).is_none());
        assert_eq!(
            stored_socials(Some(&flat), None),
            vec![SocialLink {
                label: "Instagram".to_string(),
                url: "https://instagram.com/flat".to_string(),
            }]
        );
        assert_eq!(
            stored_aliases(Some(&flat), None),
            vec!["Flat Alias".to_string()]
        );

        let live = WikiExtra {
            socials: vec![SocialLink {
                label: "Live".to_string(),
                url: "https://instagram.com/live".to_string(),
            }],
            aliases: vec!["Live Alias".to_string()],
            ..Default::default()
        };
        assert_eq!(card_socials(&live, Some(&snapshot), stored), live.socials);
        assert_eq!(
            card_aliases(None, &live, Some(&snapshot), stored),
            vec!["Live Alias".to_string()]
        );

        let data = FavCardData {
            cover: None,
            title: String::new(),
            date: String::new(),
            work_count: None,
            extra_info: None,
            work_id: String::new(),
            aliases: vec!["Data Alias".to_string()],
            wiki_url: "https://wiki.example/live".to_string(),
            catalog_url: "ftp://invalid.example/catalog".to_string(),
        };
        assert_eq!(
            card_aliases(Some(&data), &live, Some(&snapshot), stored),
            vec!["Data Alias".to_string()]
        );
        let translator = |key: &str, args: &[&str]| tf(key, args);
        assert_eq!(
            card_related_links(Some(&data), Some(&snapshot), stored, &translator),
            vec![(
                "Wikipedia".to_string(),
                "https://wiki.example/live".to_string()
            )]
        );
        assert_eq!(
            card_related_links(None, Some(&snapshot), stored, &translator),
            vec![(
                "Wikipedia".to_string(),
                "https://wiki.example/snap".to_string()
            )]
        );
    }
}
