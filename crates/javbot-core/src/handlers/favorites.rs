use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::favorites::{FavCardInfo, render_favorite_card, sort_favorites};
use crate::handlers::common::{
    empty_favorites_markup, is_allowed, lang_for_update, make_translator, t, tf,
};
use crate::models::{ActressProfile, FavoriteEntry, MergedWork, WikiExtra};
use crate::telegram::{
    CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, Message, PhotoInput, Update,
};
use crate::util::html::escape_html;
use crate::util::timefmt;
use futures_util::stream::{self, StreamExt};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

static NAME_SPLIT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[,;，；]+").expect("valid name split regex"));
const FAVORITES_LIMIT: i64 = 200;
const BATCH_SIZE: usize = 10;
const MAX_TEXT_LEN: usize = 3800;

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
        reply_html(state, msg.chat.id, &t(state, &lang, "fav_add_usage"), None).await;
        return;
    }

    let actress_names = parse_actress_names(query);
    tracing::info!("原始查询字符串: {query}");
    tracing::info!("最终的女优名字列表: {actress_names:?}");
    tracing::info!("女优名字数量: {}", actress_names.len());
    if actress_names.is_empty() {
        reply_html(state, msg.chat.id, &t(state, &lang, "fav_no_valid"), None).await;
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
            results.push(tf(state, &lang, "fav_found", &[actress_name]));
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
            let mut parts = vec![tf(state, &lang, "fav_added", &[&star_name])];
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
                    let title = work.title.as_str();
                    let date = work.date.as_str();
                    if !date.is_empty() && date != "未知" {
                        parts.push(tf(state, &lang, "fav_work_line", &[&work.id, title, date]));
                    } else {
                        parts.push(tf(
                            state,
                            &lang,
                            "fav_work_line_no_date",
                            &[&work.id, title],
                        ));
                    }
                }
            }
            results.push(parts.join("\n"));
            let _ = state
                .favorites
                .increment_stat("total_favorites_added", 1)
                .await;
        } else {
            results.push(tf(state, &lang, "fav_add_failed", &[&star_name]));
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
    edit_waiting(state, waiting.as_ref(), msg.chat.id, &text, None).await;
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
        reply_html(
            state,
            msg.chat.id,
            &t(state, &lang, "fav_unfav_usage"),
            None,
        )
        .await;
        return;
    }

    let actress_names = parse_actress_names(query);
    tracing::info!("原始查询字符串: {query}");
    tracing::info!("最终的女优名字列表: {actress_names:?}");
    tracing::info!("女优名字数量: {}", actress_names.len());
    if actress_names.is_empty() {
        reply_html(state, msg.chat.id, &t(state, &lang, "fav_no_valid"), None).await;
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
            let page = state.favorites.get_favorites(user.id, 100, None).await;
            let matched = page
                .items
                .iter()
                .find(|fav| fuzzy_match(&name, &fav.actress_name))
                .map(|fav| fav.actress_name.clone());
            match matched {
                Some(found) => name = found,
                None => {
                    results.push(tf(state, &lang, "fav_not_found", &[&name]));
                    continue;
                }
            }
        }

        let success = state.favorites.remove_favorite(user.id, &name).await;
        if success {
            results.push(tf(state, &lang, "fav_removed", &[&name]));
            let _ = state
                .favorites
                .increment_stat("total_favorites_removed", 1)
                .await;
        } else {
            results.push(tf(state, &lang, "fav_remove_failed", &[&name]));
        }
    }

    let text = format!(
        "{}\n\n{} /myfav",
        results.join("\n"),
        t(state, &lang, "fav_list_title")
    );
    edit_waiting(state, waiting.as_ref(), msg.chat.id, &text, None).await;
}

fn stored_extra(actress_data: Option<&Value>) -> Option<&serde_json::Map<String, Value>> {
    let data = actress_data?;
    let extra = data.as_object()?.get("extra_info")?;
    extra.as_object()
}

fn stored_str<'a>(extra: Option<&'a serde_json::Map<String, Value>>, key: &str) -> &'a str {
    extra
        .and_then(|map| map.get(key))
        .and_then(|value| value.as_str())
        .unwrap_or("")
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
    data.cover = state
        .cover_cache
        .get_or_download(img_url, &state.config.proxy_addr)
        .await;
    Some(data)
}

fn card_links(
    extra: &WikiExtra,
    data: Option<&FavCardData>,
    translator: crate::formatters::ui::TranslateFn<'_>,
) -> Vec<(String, String)> {
    let mut links: Vec<(String, String)> = Vec::new();
    for social in &extra.socials {
        let label = take_chars(social.label.trim(), 24);
        if !label.is_empty() && social.url.starts_with("http") {
            links.push((label, social.url.clone()));
        }
    }
    if let Some(data) = data {
        if data.wiki_url.starts_with("http") {
            links.push(("📖 Wikipedia".to_string(), data.wiki_url.clone()));
        }
        if links.len() < 3 && data.catalog_url.starts_with("http") {
            links.push((
                translator("fav_card_link_catalog", &[]),
                data.catalog_url.clone(),
            ));
        }
    }
    links.truncate(3);
    links
}

async fn render_fav_card(
    state: &Arc<AppState>,
    q: Option<&CallbackQuery>,
    msg: &Message,
    user_id: i64,
    favorites: &[FavoriteEntry],
    last_query_map: &HashMap<String, String>,
    page: i64,
    sort: &str,
    lang: &str,
    start_new: bool,
    undo_name: &str,
) {
    let sorted = sort_favorites(favorites, sort, last_query_map);
    let total = sorted.len();
    if total == 0 {
        return;
    }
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

    let info = FavCardInfo {
        birth_date: pick(&extra.birth_date, stored_str(stored, "birth_date")),
        height: pick(&extra.height, stored_str(stored, "height")),
        measurements: pick(&extra.measurements, stored_str(stored, "measurements")),
        cup: pick(&extra.cup, stored_str(stored, "cup")),
        birthplace: pick(&extra.birthplace, stored_str(stored, "birthplace")),
        blood_type: pick(&extra.blood_type, stored_str(stored, "blood_type")),
        debut: pick(&extra.debut, stored_str(stored, "debut")),
        active_years: pick(&extra.active_years, stored_str(stored, "active_years")),
        aliases: data
            .as_ref()
            .map(|item| item.aliases.clone())
            .unwrap_or_default(),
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
        links: card_links(extra, data.as_ref(), &translator),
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

    let cover = data.and_then(|item| item.cover);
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

    let mut sort = "date".to_string();
    if let Some(arg) = args.first() {
        let lowered = arg.to_lowercase();
        if matches!(lowered.as_str(), "date" | "name" | "recent") {
            sort = lowered;
        }
    }

    let favorites = state
        .favorites
        .get_favorites(user.id, FAVORITES_LIMIT, None)
        .await
        .items;
    if favorites.is_empty() {
        let kb = empty_favorites_markup(state, &lang);
        reply_html(state, msg.chat.id, &t(state, &lang, "fav_empty"), Some(&kb)).await;
        return;
    }

    let last_query_map = state.favorites.get_last_query_time_map(user.id).await;
    render_fav_card(
        state,
        None,
        msg,
        user.id,
        &favorites,
        &last_query_map,
        1,
        &sort,
        &lang,
        true,
        "",
    )
    .await;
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
    let title = take_chars(&work.title, 40);
    let mut lines = vec![
        format!("<b>👩 {}</b>", escape_html(&actress)),
        format!("🎬 <code>{}</code>", escape_html(&av_id)),
    ];
    if av_date != unknown_date {
        lines.push(format!("📅 {}", escape_html(&av_date)));
    }
    if !title.is_empty() {
        lines.push(format!("📝 {}", escape_html(&title)));
    }
    lines.push(String::new());
    lines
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
        .get_favorites(user.id, FAVORITES_LIMIT, None)
        .await
        .items;
    if favorites.is_empty() {
        let kb = empty_favorites_markup(state, &lang);
        reply_html(state, msg.chat.id, &t(state, &lang, "fav_empty"), Some(&kb)).await;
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

    let names: Vec<String> = favorites
        .iter()
        .map(|fav| fav.actress_name.clone())
        .collect();
    let results = stream::iter(names.into_iter().map(|actress_name| {
        let state = state.clone();
        async move {
            let mut works: Vec<(String, MergedWork)> = Vec::new();
            let profile = state.service.query_profile_async(&actress_name).await;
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
        edit_waiting(
            state,
            waiting.as_ref(),
            msg.chat.id,
            &t(state, &lang, "fav_latest_empty"),
            None,
        )
        .await;
        return;
    }

    if let Some(waiting) = waiting.as_ref() {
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

    let translator = make_translator(state, &lang);
    let mut sent_any = false;
    for chunk in all_works.chunks(BATCH_SIZE) {
        if send_latest_batch(state, msg.chat.id, chunk, &actress_by_id, &translator).await {
            sent_any = true;
        }
    }

    let title = translator("fav_favlatest_title", &[]);
    if sent_any && !coverless.is_empty() {
        let mut lines = vec![format!("<b>{title}</b>"), String::new()];
        for (actress_name, work) in &coverless {
            lines.extend(latest_text_line(actress_name, work, &translator));
        }
        reply_html(state, msg.chat.id, &lines.join("\n"), None).await;
    }

    if !sent_any {
        let mut index = 0usize;
        for chunk in all_works.chunks(BATCH_SIZE) {
            let mut lines = vec![format!("<b>{title}</b>"), String::new()];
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
        reply_html(
            state,
            msg.chat.id,
            &t(state, &lang, "fav_export_empty"),
            None,
        )
        .await;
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
    let favorite_button = InlineKeyboardButton::callback(
        t(state, lang, label_key),
        state.callback.act_callback_data(action, actress_name),
    );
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
            ),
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
    let favorites = state
        .favorites
        .get_favorites(user.id, FAVORITES_LIMIT, None)
        .await
        .items;
    if favorites.is_empty() {
        let kb = empty_favorites_markup(state, lang);
        let q_data = q.data.as_deref().unwrap_or("");
        let text = t(state, lang, "fav_empty");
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
    let total = favorites.len() as i64;
    let new_page = page.min(total);
    render_fav_card(
        state,
        Some(q),
        msg,
        user.id,
        &favorites,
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
    let favorites = state
        .favorites
        .get_favorites(user.id, FAVORITES_LIMIT, None)
        .await
        .items;
    if favorites.is_empty() {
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
    let favorites = state
        .favorites
        .get_favorites(user.id, FAVORITES_LIMIT, None)
        .await
        .items;
    if favorites.is_empty() {
        let kb = empty_favorites_markup(state, &lang);
        let q_data = q.data.as_deref().unwrap_or("");
        let text = t(state, &lang, "fav_empty");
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
        &last_query_map,
        page,
        sort,
        &lang,
        false,
        "",
    )
    .await;
}
