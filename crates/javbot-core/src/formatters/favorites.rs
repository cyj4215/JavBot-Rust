use crate::callback::CallbackStore;
use crate::db::favorites::favorite_search_meta;
use crate::formatters::profile::{render_link_entries, render_socials_inline};
use crate::formatters::ui::{
    TranslateFn, join_blocks, join_meta, rich_footer, rich_para, rich_title,
};
use crate::models::{FavoriteEntry, SocialLink};
use crate::telegram::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use crate::util::html::escape_html;
use crate::util::{nav, timefmt};
use chrono::{NaiveDate, NaiveDateTime};
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashMap;

const NEW_WORK_BADGE_DAYS: i64 = 14;
const ALIAS_MAX: usize = 40;
const PERSONAL_FIELD_MAX: usize = 60;
const DATE_FORMATS: [&str; 3] = ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d", "%Y/%m/%d"];
const SORT_CYCLE: [&str; 3] = ["date", "name", "recent"];
/// Telegram photo captions allow 1024 characters; keep one character of margin and
/// render longer favorite cards as text messages instead.
pub const FAV_CARD_CAPTION_LIMIT: usize = 1024;
/// Entries per page of the favorites index and the local favorites search.
pub const FAV_INDEX_PAGE_SIZE: usize = 10;
/// Number grid columns (at most two rows of five per page).
pub const FAV_INDEX_COLUMNS: usize = 5;
// The number grid is two rows of five buttons; keep it in sync with the page size.
const _: () = assert!(FAV_INDEX_PAGE_SIZE.is_multiple_of(FAV_INDEX_COLUMNS));

/// Whether a favorite card fits a photo caption (longer cards fall back to text).
pub fn favorite_card_caption_fits(caption: &str) -> bool {
    caption.chars().count() < FAV_CARD_CAPTION_LIMIT
}

static CJK_DATE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(\d{4})\s*年\s*(\d{1,2})\s*月\s*(\d{1,2})\s*日").expect("valid CJK date regex")
});
static HEIGHT_UNIT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(\d+(?:\.\d+)?)\s*(?:厘米|センチ|cm)?$").expect("valid height regex")
});
static AV_ID_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\b[A-Z]{2,8}[-_ ]?\d{2,6}\b").expect("valid AV id regex"));

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FavCardInfo {
    pub birth_date: String,
    pub height: String,
    pub measurements: String,
    pub cup: String,
    pub birthplace: String,
    pub blood_type: String,
    pub debut: String,
    pub active_years: String,
    pub aliases: Vec<String>,
    pub work_count: Option<i64>,
    pub latest_work_id: String,
    pub latest_work_title: String,
    pub latest_work_date: String,
    pub nickname: String,
    pub agency: String,
    pub hobby: String,
    pub socials: Vec<SocialLink>,
    pub related_links: Vec<(String, String)>,
}

pub fn sort_favorites(
    favorites: &[FavoriteEntry],
    sort: &str,
    last_query_map: &HashMap<String, String>,
) -> Vec<FavoriteEntry> {
    let mut sorted = favorites.to_vec();
    match sort {
        "name" => {
            sorted.sort_by(|a, b| {
                a.actress_name
                    .to_lowercase()
                    .cmp(&b.actress_name.to_lowercase())
            });
        }
        "recent" => {
            let key = |f: &FavoriteEntry| -> String {
                match last_query_map.get(&f.actress_name) {
                    Some(value) if !value.is_empty() => value.clone(),
                    _ => "\x00".to_string(),
                }
            };
            sorted.sort_by_key(|a| std::cmp::Reverse(key(a)));
        }
        _ => {
            sorted.sort_by(|a, b| {
                let a = a.created_at.as_deref().unwrap_or("");
                let b = b.created_at.as_deref().unwrap_or("");
                b.cmp(a)
            });
        }
    }
    sorted
}

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    let text = value.trim();
    if text.is_empty() {
        return None;
    }
    for format in DATE_FORMATS {
        let prefix: String = take_chars(text, format.chars().count() + 6);
        let parsed = if format.contains("%H") {
            NaiveDateTime::parse_from_str(&prefix, format)
                .ok()
                .map(|dt| dt.date())
        } else {
            NaiveDate::parse_from_str(&prefix, format).ok()
        };
        if let Some(date) = parsed {
            return Some(date);
        }
    }
    if let Some(caps) = CJK_DATE.captures(text) {
        let year = caps.get(1)?.as_str().parse::<i32>().ok()?;
        let month = caps.get(2)?.as_str().parse::<u32>().ok()?;
        let day = caps.get(3)?.as_str().parse::<u32>().ok()?;
        return NaiveDate::from_ymd_opt(year, month, day);
    }
    None
}

fn age_on(birth_date: &str, today: NaiveDate) -> Option<i64> {
    use chrono::Datelike;
    let born = parse_date(birth_date)?;
    let mut age = today.year() - born.year();
    if (today.month(), today.day()) < (born.month(), born.day()) {
        age -= 1;
    }
    let age = age as i64;
    if 0 < age && age < 120 {
        Some(age)
    } else {
        None
    }
}

fn days_since(value: &str, today: NaiveDate) -> Option<i64> {
    let since = parse_date(value)?;
    Some((today - since).num_days())
}

fn is_birthday_today(birth_date: &str, today: NaiveDate) -> bool {
    use chrono::Datelike;
    match parse_date(birth_date) {
        Some(born) => (born.month(), born.day()) == (today.month(), today.day()),
        None => false,
    }
}

fn height_segment(height: &str) -> String {
    let text = height.trim();
    if text.is_empty() {
        return String::new();
    }
    if let Some(caps) = HEIGHT_UNIT.captures(text)
        && let Some(value) = caps.get(1)
    {
        return format!("{} cm", value.as_str());
    }
    escape_html(text)
}

fn birth_segment(birth_date: &str) -> String {
    let text = birth_date.trim();
    if text.is_empty() {
        return String::new();
    }
    match parse_date(text) {
        Some(parsed) => parsed.format("%Y-%m-%d").to_string(),
        None => escape_html(text),
    }
}

fn segments(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|part| !part.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ")
}

fn primary_alias(name: &str, aliases: &[String]) -> String {
    for alias in aliases {
        let cleaned = alias.trim();
        if !cleaned.is_empty() && cleaned.to_lowercase() != name.to_lowercase() {
            return take_chars(cleaned, ALIAS_MAX);
        }
    }
    String::new()
}

fn trim_text(text: &str, limit: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= limit {
        text.to_string()
    } else {
        format!("{}…", take_chars(text, limit.saturating_sub(1)))
    }
}

fn latest_work_segment(info: &FavCardInfo, t: TranslateFn<'_>) -> String {
    let raw_label = if !info.latest_work_id.is_empty() {
        info.latest_work_id.clone()
    } else {
        trim_text(&info.latest_work_title, ALIAS_MAX)
    };
    let label = raw_label.trim().to_string();
    if label.is_empty() {
        return String::new();
    }
    let short_date = if !info.latest_work_date.is_empty() && info.latest_work_date != "未知" {
        if info.latest_work_date.chars().count() >= 10 {
            escape_html(
                &info
                    .latest_work_date
                    .chars()
                    .skip(5)
                    .take(5)
                    .collect::<String>(),
            )
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let value = segments(&[escape_html(&label), short_date]);
    t("fav_card_latest", &[&value])
}

pub fn render_favorite_card(
    fav: &FavoriteEntry,
    position: usize,
    total: usize,
    info: Option<&FavCardInfo>,
    sort: &str,
    last_query_map: &HashMap<String, String>,
    today: NaiveDate,
    callback: &CallbackStore,
    t: TranslateFn<'_>,
) -> (String, InlineKeyboardMarkup) {
    let default_info = FavCardInfo::default();
    let info = info.unwrap_or(&default_info);
    let position = position.min(total).max(1);

    let name = escape_html(&fav.actress_name);
    let created = timefmt::fmt_date(fav.created_at.as_deref());
    let last_query = timefmt::fmt_date(last_query_map.get(&fav.actress_name).map(|s| s.as_str()));

    // Title-first: the escaped name leads with the semantic 👩 prefix, position in italics.
    let position_label = t("fav_position", &[&position.to_string(), &total.to_string()]);
    let mut lines = vec![if position_label.is_empty() {
        format!("<b>👩 {name}</b>")
    } else {
        format!("<b>👩 {name}</b>  <i>{}</i>", escape_html(&position_label))
    }];

    let mut badges: Vec<String> = Vec::new();
    if is_birthday_today(&info.birth_date, today) {
        badges.push(escape_html(&t("fav_card_badge_birthday", &[])));
    }
    if let Some(days) = days_since(&info.latest_work_date, today)
        && (0..=NEW_WORK_BADGE_DAYS).contains(&days)
    {
        badges.push(escape_html(&t(
            "fav_card_badge_new_work",
            &[&days.to_string()],
        )));
    }
    if !badges.is_empty() {
        lines.push(format!("<i>{}</i>", badges.join(" · ")));
    }

    let alias = primary_alias(&fav.actress_name, &info.aliases);
    if !alias.is_empty() {
        lines.push(format!("<i>✨ {}</i>", escape_html(&alias)));
    }

    let personal = join_meta(&[
        if !info.nickname.trim().is_empty() {
            t(
                "detail_nickname",
                &[&escape_html(&trim_text(&info.nickname, PERSONAL_FIELD_MAX))],
            )
        } else {
            String::new()
        },
        if !info.agency.trim().is_empty() {
            t(
                "detail_agency",
                &[&escape_html(&trim_text(&info.agency, PERSONAL_FIELD_MAX))],
            )
        } else {
            String::new()
        },
        if !info.hobby.trim().is_empty() {
            t(
                "detail_hobby",
                &[&escape_html(&trim_text(&info.hobby, PERSONAL_FIELD_MAX))],
            )
        } else {
            String::new()
        },
    ]);
    if !personal.is_empty() {
        lines.push(personal);
    }

    let age = age_on(&info.birth_date, today);
    let birth = if info.birth_date.trim().is_empty() {
        String::new()
    } else {
        let mut value = vec![t("profile_birth", &[&birth_segment(&info.birth_date)])];
        if let Some(age) = age {
            value.push(t("fav_card_age", &[&age.to_string()]));
        }
        value.join(" · ")
    };
    let height = if info.height.trim().is_empty() {
        String::new()
    } else {
        t("profile_height", &[&height_segment(&info.height)])
    };
    let vitals = join_meta(&[
        birth,
        height,
        if !info.cup.is_empty() {
            t("fav_seg_cup", &[&escape_html(&info.cup)])
        } else {
            String::new()
        },
        if !info.birthplace.is_empty() {
            t("detail_birthplace", &[&escape_html(&info.birthplace)])
        } else {
            String::new()
        },
    ]);
    if !vitals.is_empty() {
        lines.push(vitals);
    }

    let body = join_meta(&[
        if !info.measurements.is_empty() {
            t("profile_measurements", &[&escape_html(&info.measurements)])
        } else {
            String::new()
        },
        if !info.blood_type.is_empty() {
            t("fav_seg_blood", &[&escape_html(&info.blood_type)])
        } else {
            String::new()
        },
    ]);
    if !body.is_empty() {
        lines.push(body);
    }

    let career = join_meta(&[
        if !info.debut.is_empty() {
            t("fav_seg_debut", &[&escape_html(&info.debut)])
        } else {
            String::new()
        },
        if !info.active_years.is_empty() {
            t("fav_seg_active", &[&escape_html(&info.active_years)])
        } else {
            String::new()
        },
    ]);
    if !career.is_empty() {
        lines.push(career);
    }

    let work_count_segment = match info.work_count {
        Some(count) if count != 0 => t("fav_card_works_line", &[&count.to_string()]),
        _ => String::new(),
    };
    let works = join_meta(&[work_count_segment, latest_work_segment(info, t)]);
    if !works.is_empty() {
        lines.push(works);
    }

    let related = render_link_entries(&info.related_links, 4);
    if !related.is_empty() {
        lines.push(String::new());
        lines.push(format!("<b>{}</b>", t("ui_section_links", &[])));
        lines.push(related);
    }
    let socials = render_socials_inline(&info.socials);
    if !socials.is_empty() {
        lines.push(String::new());
        lines.push(format!("<b>{}</b>", t("ui_section_socials", &[])));
        lines.push(socials);
    }

    if !created.is_empty() && !last_query.is_empty() {
        lines.push(t("fav_card_meta", &[&created, &last_query]));
    } else if !created.is_empty() {
        lines.push(t("fav_card_added", &[&created]));
    }

    (
        lines.join("\n"),
        build_keyboard(fav, position, total, sort, callback, t),
    )
}

fn build_keyboard(
    fav: &FavoriteEntry,
    position: usize,
    total: usize,
    sort: &str,
    callback: &CallbackStore,
    t: TranslateFn<'_>,
) -> InlineKeyboardMarkup {
    let mut nav_row: Vec<InlineKeyboardButton> = Vec::new();
    if position > 1 {
        nav_row.push(InlineKeyboardButton::callback(
            t("nav_prev", &[]),
            nav::encode_nav(
                "favlist",
                &[("page", &(position - 1).to_string()), ("sort", sort)],
            ),
        ));
    }
    nav_row.push(InlineKeyboardButton::callback(
        t("fav_card_profile", &[]),
        callback.act_callback_data(
            "favquery",
            &format!("{}|{}|{}", fav.actress_name, position, sort),
        ),
    ));
    let favlist_nav = nav::encode_nav(
        "favlist",
        &[("page", &position.to_string()), ("sort", sort)],
    );
    nav_row.push(InlineKeyboardButton::callback(
        t("fav_card_works", &[]),
        callback.act_callback_data(
            "works",
            &format!("{}|0|src={}", fav.actress_name, favlist_nav),
        ),
    ));
    if position < total {
        nav_row.push(InlineKeyboardButton::callback(
            t("nav_next", &[]),
            nav::encode_nav(
                "favlist",
                &[("page", &(position + 1).to_string()), ("sort", sort)],
            ),
        ));
    }
    let mut keyboard: Vec<Vec<InlineKeyboardButton>> = vec![nav_row];

    let next_sort = match SORT_CYCLE.iter().position(|item| *item == sort) {
        Some(index) => SORT_CYCLE[(index + 1) % SORT_CYCLE.len()],
        None => "date",
    };
    let sort_label = t("sort_label", &[&t(&format!("sort_{sort}"), &[sort])]);
    keyboard.push(vec![
        InlineKeyboardButton::callback(
            sort_label,
            nav::encode_nav("favlist", &[("page", "1"), ("sort", next_sort)]),
        ),
        InlineKeyboardButton::callback(t("nav_menu", &[]), nav::encode_nav("menu", &[])),
    ]);
    // Index + local search shortcuts sit above the destructive action.
    let index_page = ((position.saturating_sub(1)) / FAV_INDEX_PAGE_SIZE + 1).to_string();
    keyboard.push(vec![
        InlineKeyboardButton::callback(
            t("fav_index_btn", &[]),
            nav::encode_nav("favindex", &[("page", &index_page), ("sort", sort)]),
        ),
        InlineKeyboardButton::callback(t("fav_search_again_btn", &[]), "hub:favsearch"),
    ]);
    // Unfavorite is the one destructive action: danger, on its own row.
    keyboard.push(vec![
        InlineKeyboardButton::callback(
            t("fav_card_unfav", &[]),
            callback.act_callback_data(
                "unfavnow",
                &format!("{}|{}|{}", fav.actress_name, position, sort),
            ),
        )
        .with_style("danger"),
    ]);
    InlineKeyboardMarkup::new(keyboard)
}

pub fn looks_like_av_id(text: &str) -> bool {
    let query = text.trim().to_uppercase();
    AV_ID_RE.is_match(&query)
}

// ----- favorites index (catalogue) -----

/// Canonical sort key: anything other than `name`/`recent` means `date`.
pub fn normalize_fav_sort(sort: &str) -> &'static str {
    match sort {
        "name" => "name",
        "recent" => "recent",
        _ => "date",
    }
}

/// The next sort the "排序 · X" button cycles to (date → name → recent → date).
pub fn next_fav_sort(sort: &str) -> &'static str {
    let sort = normalize_fav_sort(sort);
    match SORT_CYCLE.iter().position(|item| *item == sort) {
        Some(index) => SORT_CYCLE[(index + 1) % SORT_CYCLE.len()],
        None => "date",
    }
}

/// Page count for `total` entries (at least 1).
pub fn fav_total_pages(total: usize) -> usize {
    total.div_ceil(FAV_INDEX_PAGE_SIZE).max(1)
}

/// Entries of `page` (1-based) plus the clamped page and page count.
pub fn fav_page_slice<T>(entries: &[T], page: usize) -> (&[T], usize, usize) {
    let total_pages = fav_total_pages(entries.len());
    let page = page.clamp(1, total_pages);
    let start = (page - 1) * FAV_INDEX_PAGE_SIZE;
    let end = (start + FAV_INDEX_PAGE_SIZE).min(entries.len());
    let slice = entries.get(start..end).unwrap_or(&[]);
    (slice, page, total_pages)
}

fn fav_index_number(index: usize) -> String {
    format!("{index:02}")
}

/// Numbered entries separated by blank lines, e.g. `<b>01</b>  <code>name</code>`.
fn fav_entry_lines(entries: &[FavoriteEntry], start_index: usize) -> Vec<String> {
    let mut lines = Vec::with_capacity(entries.len() * 2);
    for (offset, fav) in entries.iter().enumerate() {
        if offset > 0 {
            lines.push(String::new());
        }
        lines.push(format!(
            "<b>{}</b>  <code>{}</code>",
            fav_index_number(start_index + offset),
            escape_html(fav.actress_name.trim())
        ));
    }
    lines
}

/// Plain-HTML favorites catalogue card with copyable `<code>` names. `entries`
/// is the complete sorted list (the total is its length); `page` is 1-based and
/// clamped into range; `sort` is the raw callback value (normalized for display
/// and next pages). Returns the text, the clamped page and its keyboard.
pub fn format_favorites_index(
    entries: &[FavoriteEntry],
    page: usize,
    sort: &str,
    t: TranslateFn<'_>,
) -> (String, usize, InlineKeyboardMarkup) {
    if entries.is_empty() {
        return (
            t("fav_empty", &[]),
            1,
            InlineKeyboardMarkup::new(Vec::new()),
        );
    }
    let total_pages = fav_total_pages(entries.len());
    let page = page.clamp(1, total_pages);
    let (slice, _, _) = fav_page_slice(entries, page);
    let total = entries.len();
    let total_label = t("fav_total", &[&total.to_string()]);
    let subtitle = if total_pages > 1 {
        let page_label = t(
            "fav_page_info",
            &[&page.to_string(), &total_pages.to_string()],
        );
        format!("{total_label} · {page_label}")
    } else {
        total_label
    };
    let sort_key = normalize_fav_sort(sort);
    let sort_label = t(
        "sort_label",
        &[&t(&format!("sort_{sort_key}"), &[sort_key])],
    );
    let start_index = (page - 1) * FAV_INDEX_PAGE_SIZE + 1;
    let mut lines = vec![
        format!("<b>{}</b>", t("fav_list_title", &[])),
        format!("<i>{}</i>", escape_html(&subtitle)),
        String::new(),
    ];
    lines.extend(fav_entry_lines(slice, start_index));
    lines.push(String::new());
    lines.push(format!("<i>{}</i>", t("fav_index_hint", &[])));
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    for (row_idx, chunk) in slice.chunks(FAV_INDEX_COLUMNS).enumerate() {
        rows.push(
            chunk
                .iter()
                .enumerate()
                .map(|(col, _)| {
                    let position = start_index + row_idx * FAV_INDEX_COLUMNS + col;
                    InlineKeyboardButton::callback(
                        fav_index_number(position),
                        nav::encode_nav(
                            "favlist",
                            &[("page", &position.to_string()), ("sort", sort_key)],
                        ),
                    )
                })
                .collect(),
        );
    }
    if total_pages > 1 {
        let mut pager: Vec<InlineKeyboardButton> = Vec::new();
        if page > 1 {
            pager.push(InlineKeyboardButton::callback(
                t("fav_page_prev", &[]),
                nav::encode_nav(
                    "favindex",
                    &[("page", &(page - 1).to_string()), ("sort", sort_key)],
                ),
            ));
        }
        if page < total_pages {
            pager.push(InlineKeyboardButton::callback(
                t("fav_page_next", &[]),
                nav::encode_nav(
                    "favindex",
                    &[("page", &(page + 1).to_string()), ("sort", sort_key)],
                ),
            ));
        }
        if !pager.is_empty() {
            rows.push(pager);
        }
    }
    rows.push(vec![
        InlineKeyboardButton::callback(t("fav_search_again_btn", &[]), "hub:favsearch")
            .with_style("primary"),
        InlineKeyboardButton::callback(
            sort_label,
            nav::encode_nav(
                "favindex",
                &[("page", "1"), ("sort", next_fav_sort(sort_key))],
            ),
        ),
    ]);
    rows.push(vec![
        InlineKeyboardButton::callback(t("nav_back_collection", &[]), "hub:collection"),
        InlineKeyboardButton::callback(t("nav_menu", &[]), nav::encode_nav("menu", &[])),
    ]);
    (lines.join("\n"), page, InlineKeyboardMarkup::new(rows))
}

/// Rich prompt shown after `hub:favsearch` while waiting for the keyword.
pub fn format_fav_search_prompt(
    total: usize,
    t: TranslateFn<'_>,
) -> (String, InlineKeyboardMarkup) {
    let text = join_blocks(&[
        rich_title(&t("fav_search_title", &[])),
        rich_para(&t("fav_search_prompt", &[&total.to_string()])),
        rich_footer(&t("fav_search_prompt_hint", &[])),
    ]);
    let keyboard = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        t("search_cancel_btn", &[]),
        "hub:favsearchcancel",
    )]]);
    (text, keyboard)
}

/// Keyword normalization for local favorites search: trimmed, display/matching
/// prefix of at most 80 characters, lower-cased and NFKC-normalized for matching.
/// Returns `(display_keyword, match_keyword)`; `None` when the trimmed keyword is empty.
pub fn normalize_fav_search_keyword(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let display = take_chars(trimmed, FAV_SEARCH_KEYWORD_MAX);
    let needle = crate::util::text::normalize_name(&display).to_lowercase();
    if needle.trim().is_empty() {
        return None;
    }
    Some((display, needle))
}

pub const FAV_SEARCH_KEYWORD_MAX: usize = 80;

/// Filter an already sorted (global-position) favorites list by the normalized
/// keyword, matching the favorite name, its stored aliases or its nickname
/// (case-insensitive substring after NFKC normalization). Returns
/// `(global_position, entry)` pairs in the same relative order.
pub fn filter_favorites_local(
    sorted_favorites: &[FavoriteEntry],
    needle: &str,
) -> Vec<(usize, FavoriteEntry)> {
    let needle = crate::util::text::normalize_name(needle).to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    sorted_favorites
        .iter()
        .enumerate()
        .filter(|(_, fav)| {
            let name = crate::util::text::normalize_name(&fav.actress_name).to_lowercase();
            if name.contains(&needle) {
                return true;
            }
            let meta = favorite_search_meta(fav.actress_data.as_ref());
            meta.aliases.iter().any(|alias| {
                crate::util::text::normalize_name(alias)
                    .to_lowercase()
                    .contains(&needle)
            }) || crate::util::text::normalize_name(&meta.nickname)
                .to_lowercase()
                .contains(&needle)
        })
        .map(|(index, fav)| (index + 1, fav.clone()))
        .collect()
}

/// Plain-HTML search results page. `matches` holds `(global_position, entry)`
/// sorted by the global list order; `page` is 1-based and clamped. Result rows
/// are numbered locally (1-based across pages); number buttons open the
/// `favlist` card at the entry's global position. `signed` builds the signed
/// `favfind:<query>|<page>` callback data.
pub fn format_fav_search_results(
    query_display: &str,
    matches: &[(usize, FavoriteEntry)],
    page: usize,
    sort: &str,
    signed: &dyn Fn(&str, &str) -> String,
    t: TranslateFn<'_>,
) -> (String, usize, InlineKeyboardMarkup) {
    let (slice, page, total_pages) = fav_page_slice(matches, page);
    let mut lines = vec![
        format!("<b>{}</b>", t("fav_search_title", &[])),
        t("fav_search_query", &[&escape_html(query_display)]),
    ];
    if matches.is_empty() {
        lines.push(String::new());
        lines.push(format!("<i>{}</i>", t("fav_search_empty", &[])));
        lines.push(format!("<i>{}</i>", t("fav_search_empty_hint", &[])));
    } else {
        let total = matches.len();
        let subtitle = if total_pages > 1 {
            t(
                "fav_search_matches",
                &[
                    &total.to_string(),
                    &page.to_string(),
                    &total_pages.to_string(),
                ],
            )
        } else {
            t("fav_total", &[&total.to_string()])
        };
        lines.push(format!("<i>{}</i>", escape_html(&subtitle)));
        lines.push(String::new());
        let start_index = (page - 1) * FAV_INDEX_PAGE_SIZE + 1;
        for (offset, (_, fav)) in slice.iter().enumerate() {
            lines.push(format!(
                "<b>{}</b>  <code>{}</code>",
                fav_index_number(start_index + offset),
                escape_html(fav.actress_name.trim())
            ));
            if offset + 1 < slice.len() {
                lines.push(String::new());
            }
        }
        lines.push(String::new());
        lines.push(format!("<i>{}</i>", t("fav_index_hint", &[])));
    }
    let sort_key = normalize_fav_sort(sort);
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    if !matches.is_empty() {
        let start_index = (page - 1) * FAV_INDEX_PAGE_SIZE + 1;
        for (row_idx, chunk) in slice.chunks(FAV_INDEX_COLUMNS).enumerate() {
            rows.push(
                chunk
                    .iter()
                    .enumerate()
                    .map(|(col, (global_pos, _))| {
                        let local = start_index + row_idx * FAV_INDEX_COLUMNS + col;
                        InlineKeyboardButton::callback(
                            fav_index_number(local),
                            nav::encode_nav(
                                "favlist",
                                &[("page", &global_pos.to_string()), ("sort", sort_key)],
                            ),
                        )
                    })
                    .collect(),
            );
        }
    }
    if !matches.is_empty() && total_pages > 1 {
        let payload = |target: usize| format!("{}|{}", query_display, target);
        let mut pager: Vec<InlineKeyboardButton> = Vec::new();
        if page > 1 {
            pager.push(InlineKeyboardButton::callback(
                t("fav_page_prev", &[]),
                signed("favfind", &payload(page - 1)),
            ));
        }
        if page < total_pages {
            pager.push(InlineKeyboardButton::callback(
                t("fav_page_next", &[]),
                signed("favfind", &payload(page + 1)),
            ));
        }
        if !pager.is_empty() {
            rows.push(pager);
        }
    }
    rows.push(vec![
        InlineKeyboardButton::callback(t("fav_search_again", &[]), "hub:favsearch")
            .with_style("primary"),
        InlineKeyboardButton::callback(
            t("fav_index_btn", &[]),
            nav::encode_nav("favindex", &[("page", "1"), ("sort", "date")]),
        ),
    ]);
    // `search` payloads are split on '|' by `search_action`; replace it so a
    // keyword containing '|' is searched whole rather than truncated.
    let global_query = query_display.replace('|', " ");
    rows.push(vec![
        InlineKeyboardButton::callback(
            t("fav_search_global", &[]),
            signed("search", &global_query),
        ),
        InlineKeyboardButton::callback(t("nav_menu", &[]), nav::encode_nav("menu", &[])),
    ]);
    (lines.join("\n"), page, InlineKeyboardMarkup::new(rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf(key: &str, args: &[&str]) -> String {
        if args.is_empty() {
            return key.to_string();
        }
        format!("{}:{}", key, args.join("/"))
    }

    fn make_store() -> (tempfile::TempDir, CallbackStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = CallbackStore::new(604_800, dir.path().join("callbacks.json")).unwrap();
        (dir, store)
    }

    fn favs() -> Vec<FavoriteEntry> {
        vec![
            FavoriteEntry {
                actress_name: "B Actress".to_string(),
                created_at: Some("2026-03-01 10:00:00".to_string()),
                ..Default::default()
            },
            FavoriteEntry {
                actress_name: "A Actress".to_string(),
                created_at: Some("2026-01-15 08:00:00".to_string()),
                ..Default::default()
            },
            FavoriteEntry {
                actress_name: "C Actress".to_string(),
                created_at: Some("2026-02-20 12:00:00".to_string()),
                ..Default::default()
            },
        ]
    }

    #[test]
    fn sorts_by_name_date_and_recent() {
        let list = favs();
        let map: HashMap<String, String> = [
            ("B Actress".to_string(), "2026-05-10 15:00:00".to_string()),
            ("A Actress".to_string(), "2026-04-01 10:00:00".to_string()),
        ]
        .into_iter()
        .collect();
        let names = |sort: &str| -> Vec<String> {
            sort_favorites(&list, sort, &map)
                .into_iter()
                .map(|f| f.actress_name)
                .collect()
        };
        assert_eq!(names("name"), vec!["A Actress", "B Actress", "C Actress"]);
        assert_eq!(names("date"), vec!["B Actress", "C Actress", "A Actress"]);
        assert_eq!(names("recent"), vec!["B Actress", "A Actress", "C Actress"]);
        assert_eq!(
            names("invalid"),
            vec!["B Actress", "C Actress", "A Actress"]
        );
    }

    #[test]
    fn looks_like_av_id_matches_python_cases() {
        for value in [
            "SSIS-123", "MIDE-999", "ABP-001", "SSIS123", "ABP001", "ssis-123",
        ] {
            assert!(looks_like_av_id(value), "{value}");
        }
        for value in ["三上悠亜", "hello world", "12345", "A-1"] {
            assert!(!looks_like_av_id(value), "{value}");
        }
    }

    #[test]
    fn card_fields_badges_and_keyboard() {
        let (_dir, store) = make_store();
        let fav = FavoriteEntry {
            actress_name: "青空ひかり".to_string(),
            created_at: Some("2026-11-02".to_string()),
            ..Default::default()
        };
        let info = FavCardInfo {
            birth_date: "1999-12-07".to_string(),
            height: "153 厘米".to_string(),
            cup: "D".to_string(),
            measurements: "85 - 58 - 83 cm".to_string(),
            birthplace: "愛知県".to_string(),
            blood_type: "A".to_string(),
            debut: "2015".to_string(),
            active_years: "2015-2023".to_string(),
            aliases: vec!["Aozora Hikari".to_string()],
            work_count: Some(126),
            latest_work_id: "SSIS-999".to_string(),
            latest_work_date: "2026-12-05".to_string(),
            nickname: "ひかり".to_string(),
            agency: "Test Agency".to_string(),
            hobby: "映画".to_string(),
            socials: vec![
                SocialLink {
                    label: "X/Twitter".to_string(),
                    url: "https://x.com/a".to_string(),
                },
                SocialLink {
                    label: "Instagram".to_string(),
                    url: "https://instagram.com/i".to_string(),
                },
                SocialLink {
                    label: "Blog".to_string(),
                    url: "https://blog.example/a".to_string(),
                },
            ],
            related_links: vec![
                ("Wikipedia".to_string(), "https://w.org/a".to_string()),
                ("Catalog".to_string(), "https://c.com/a".to_string()),
            ],
            ..Default::default()
        };
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let (text, kb) = render_favorite_card(
            &fav,
            1,
            3,
            Some(&info),
            "date",
            &HashMap::new(),
            today,
            &store,
            &tf,
        );
        assert!(
            text.starts_with("<b>👩 青空ひかり</b>  <i>fav_position:1/3</i>"),
            "{text}"
        );
        assert!(
            text.contains("<i>fav_card_badge_birthday · fav_card_badge_new_work:2</i>"),
            "{text}"
        );
        assert!(!text.contains("〔"), "{text}");
        assert!(!text.contains("<code>〔"));
        assert!(text.contains("<i>✨ Aozora Hikari</i>"), "{text}");
        assert!(text.contains(
            "profile_birth:1999-12-07 · fav_card_age:27 · profile_height:153 cm · fav_seg_cup:D · detail_birthplace:愛知県"
        ));
        assert!(text.contains("profile_measurements:85 - 58 - 83 cm · fav_seg_blood:A"));
        assert!(text.contains("fav_seg_debut:2015 · fav_seg_active:2015-2023"));
        assert!(text.contains("fav_card_works_line:126 · fav_card_latest:SSIS-999 · 12-05"));
        assert!(text.contains("fav_card_added:2026-11-02"));
        assert!(
            text.contains("detail_nickname:ひかり · detail_agency:Test Agency · detail_hobby:映画")
        );
        assert!(text.contains(
            "<b>ui_section_links</b>\n<a href=\"https://w.org/a\">Wikipedia</a> · <a href=\"https://c.com/a\">Catalog</a>"
        ));
        assert!(text.contains(
            "<b>ui_section_socials</b>\n<a href=\"https://x.com/a\">X/Twitter · @a</a> · <a href=\"https://instagram.com/i\">Instagram · @i</a> · <a href=\"https://blog.example/a\">Blog · blog.example/a</a>"
        ));
        assert_eq!(kb.inline_keyboard.len(), 4);
        assert_eq!(kb.inline_keyboard[0].len(), 3);
        assert!(
            kb.inline_keyboard
                .iter()
                .flatten()
                .all(|button| button.url.is_none()),
            "social/link buttons must not exist on favorite cards"
        );
        assert!(
            kb.inline_keyboard[0][0]
                .callback_data
                .as_deref()
                .unwrap()
                .starts_with("act:favquery:")
        );
        let works = kb.inline_keyboard[0][1].callback_data.as_deref().unwrap();
        let token = works.strip_prefix("act:").unwrap();
        assert_eq!(
            store.resolve_callback("works", token, false).as_deref(),
            Some("青空ひかり|0|src=nav:page:favlist:page:1:sort:date")
        );
        let tools = &kb.inline_keyboard[1];
        assert_eq!(
            tools[0].callback_data.as_deref(),
            Some("nav:page:favlist:page:1:sort:name")
        );
        assert_eq!(tools[1].callback_data.as_deref(), Some("nav:page:menu"));
        // Index + local search shortcuts open the catalogue page of this card.
        let shortcuts = &kb.inline_keyboard[2];
        assert_eq!(shortcuts.len(), 2);
        assert_eq!(shortcuts[0].text, "fav_index_btn");
        assert_eq!(
            shortcuts[0].callback_data.as_deref(),
            Some("nav:page:favindex:page:1:sort:date")
        );
        assert_eq!(shortcuts[1].text, "fav_search_again_btn");
        assert_eq!(shortcuts[1].callback_data.as_deref(), Some("hub:favsearch"));
        let bottom = kb.inline_keyboard.last().unwrap();
        assert_eq!(bottom.len(), 1);
        assert!(
            bottom[0]
                .callback_data
                .as_deref()
                .unwrap()
                .starts_with("act:unfavnow:")
        );
        // Only 取消收藏 carries danger; every other button stays default.
        assert_eq!(bottom[0].style.as_deref(), Some("danger"));
        for row in &kb.inline_keyboard[..kb.inline_keyboard.len() - 1] {
            for button in row {
                assert!(button.style.is_none(), "unexpected style on {button:?}");
            }
        }
    }

    #[test]
    fn card_without_position_uses_name_only_and_badges_are_escaped() {
        let (_dir, store) = make_store();
        let fav = FavoriteEntry {
            actress_name: "A & <B>".to_string(),
            created_at: Some("2026-11-02".to_string()),
            ..Default::default()
        };
        let info = FavCardInfo {
            latest_work_date: "2026-12-05".to_string(),
            ..Default::default()
        };
        let (text, _) = render_favorite_card(
            &fav,
            1,
            1,
            Some(&info),
            "date",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
            &store,
            &tf,
        );
        let first = text.lines().next().unwrap();
        assert_eq!(
            first, "<b>👩 A &amp; &lt;B&gt;</b>  <i>fav_position:1/1</i>",
            "{text}"
        );
        // An empty position translation drops the italic position entirely.
        let no_position = |key: &str, args: &[&str]| -> String {
            if key == "fav_position" {
                String::new()
            } else {
                tf(key, args)
            }
        };
        let (text, _) = render_favorite_card(
            &fav,
            1,
            1,
            Some(&info),
            "date",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
            &store,
            &no_position,
        );
        assert_eq!(
            text.lines().next().unwrap(),
            "<b>👩 A &amp; &lt;B&gt;</b>",
            "{text}"
        );
        assert!(text.contains("<i>fav_card_badge_new_work:2</i>"), "{text}");
    }

    #[test]
    fn middle_position_keyboard_and_unknown_sort() {
        let (_dir, store) = make_store();
        let fav = FavoriteEntry {
            actress_name: "三上悠亜".to_string(),
            created_at: Some("2026-05-01".to_string()),
            ..Default::default()
        };
        let (_, kb) = render_favorite_card(
            &fav,
            2,
            12,
            None,
            "date",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
            &store,
            &tf,
        );
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:favlist:page:1:sort:date")
        );
        assert_eq!(
            kb.inline_keyboard[0][3].callback_data.as_deref(),
            Some("nav:page:favlist:page:3:sort:date")
        );
        // Position 2 lives on catalogue page 1; the shortcut keeps the sort.
        assert_eq!(
            kb.inline_keyboard[2][0].callback_data.as_deref(),
            Some("nav:page:favindex:page:1:sort:date")
        );
        // Position 11+ maps to catalogue page 2 (floor((position-1)/10)+1).
        let (_, kb_second) = render_favorite_card(
            &fav,
            11,
            30,
            None,
            "name",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
            &store,
            &tf,
        );
        assert_eq!(
            kb_second.inline_keyboard[2][0].callback_data.as_deref(),
            Some("nav:page:favindex:page:2:sort:name")
        );
        let (_, kb_twenty) = render_favorite_card(
            &fav,
            21,
            30,
            None,
            "date",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
            &store,
            &tf,
        );
        assert_eq!(
            kb_twenty.inline_keyboard[2][0].callback_data.as_deref(),
            Some("nav:page:favindex:page:3:sort:date")
        );
        let works = kb.inline_keyboard[0][2].callback_data.as_deref().unwrap();
        let token = works.strip_prefix("act:").unwrap();
        assert_eq!(
            store.resolve_callback("works", token, false).as_deref(),
            Some("三上悠亜|0|src=nav:page:favlist:page:2:sort:date")
        );
        let unfav = kb.inline_keyboard.last().unwrap()[0]
            .callback_data
            .as_deref()
            .unwrap();
        let token = unfav.strip_prefix("act:").unwrap();
        assert_eq!(
            store.resolve_callback("unfavnow", token, false).as_deref(),
            Some("三上悠亜|2|date")
        );
        let (_, kb2) = render_favorite_card(
            &fav,
            1,
            3,
            None,
            "bogus",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
            &store,
            &tf,
        );
        let sort_row = kb2
            .inline_keyboard
            .iter()
            .find(|row| row.len() == 2 && row[1].callback_data.as_deref() == Some("nav:page:menu"))
            .unwrap();
        assert_eq!(
            sort_row[0].callback_data.as_deref(),
            Some("nav:page:favlist:page:1:sort:date")
        );
    }

    #[test]
    fn birthday_and_age_understand_cjk_dates() {
        let (_dir, store) = make_store();
        let fav = FavoriteEntry {
            actress_name: "X".to_string(),
            created_at: Some("2026-05-01".to_string()),
            ..Default::default()
        };
        let info = FavCardInfo {
            birth_date: "1999年12月7日".to_string(),
            ..Default::default()
        };
        let (text, _) = render_favorite_card(
            &fav,
            1,
            1,
            Some(&info),
            "date",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
            &store,
            &tf,
        );
        assert!(text.contains("fav_card_badge_birthday"));
        assert!(text.contains("profile_birth:1999-12-07 · fav_card_age:27"));
    }

    #[test]
    fn html_escaping_and_missing_fields() {
        let (_dir, store) = make_store();
        let fav = FavoriteEntry {
            actress_name: "<b>三上</b>".to_string(),
            created_at: Some("2026-05-01".to_string()),
            ..Default::default()
        };
        let (text, _) = render_favorite_card(
            &fav,
            1,
            3,
            Some(&FavCardInfo::default()),
            "date",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
            &store,
            &tf,
        );
        assert!(text.contains("&lt;b&gt;三上&lt;/b&gt;"));
        assert!(!text.contains("<b>三上</b>"));
        assert!(!text.contains("profile_birth"));
        assert!(!text.contains("profile_measurements"));
        assert!(!text.contains("fav_seg_debut"));
        assert!(!text.contains("fav_card_works_line"));
        assert!(!text.contains("detail_nickname"));
        assert!(!text.contains("detail_agency"));
        assert!(!text.contains("detail_hobby"));
        assert!(!text.contains("ui_section_socials"));
        assert!(!text.contains("ui_section_links"));
    }

    #[test]
    fn personal_fields_related_links_and_socials_escape_html_and_skip_unsafe_urls() {
        let (_dir, store) = make_store();
        let fav = FavoriteEntry {
            actress_name: "Actress".to_string(),
            created_at: Some("2026-05-01".to_string()),
            ..Default::default()
        };
        let info = FavCardInfo {
            nickname: "<b>Nick</b>".to_string(),
            agency: "A&B".to_string(),
            hobby: "   ".to_string(),
            socials: vec![
                SocialLink {
                    label: "<X>".to_string(),
                    url: "https://x.com/handle".to_string(),
                },
                SocialLink {
                    label: "<i>Bad</i>".to_string(),
                    url: "javascript:alert(1)".to_string(),
                },
                SocialLink {
                    label: " ".to_string(),
                    url: "data:text/html,hi".to_string(),
                },
            ],
            related_links: vec![
                ("Wiki <x>".to_string(), "https://wiki.example/a".to_string()),
                ("Bad'".to_string(), "javascript:alert(1)".to_string()),
            ],
            ..Default::default()
        };
        let (text, kb) = render_favorite_card(
            &fav,
            1,
            1,
            Some(&info),
            "date",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
            &store,
            &tf,
        );
        assert!(text.contains("detail_nickname:&lt;b&gt;Nick&lt;/b&gt; · detail_agency:A&amp;B"));
        assert!(!text.contains("detail_hobby"));
        assert!(text.contains(
            "<b>ui_section_links</b>\n<a href=\"https://wiki.example/a\">Wiki &lt;x&gt;</a>"
        ));
        assert!(!text.contains("javascript:"));
        assert!(!text.contains("data:text"));
        assert!(text.contains(
            "<b>ui_section_socials</b>\n<a href=\"https://x.com/handle\">&lt;X&gt; · @handle</a> · &lt;i&gt;Bad&lt;/i&gt;"
        ));
        assert!(!text.contains("<b>Nick</b>"));
        assert!(kb.inline_keyboard.iter().flatten().all(|b| b.url.is_none()));
    }

    #[test]
    fn long_cards_exceed_caption_limit_for_text_fallback() {
        assert!(favorite_card_caption_fits(&"a".repeat(1023)));
        assert!(!favorite_card_caption_fits(&"a".repeat(1024)));

        let (_dir, store) = make_store();
        let fav = FavoriteEntry {
            actress_name: "Long Card".to_string(),
            created_at: Some("2026-05-01".to_string()),
            ..Default::default()
        };
        let long_socials: Vec<SocialLink> = (0..8)
            .map(|idx| SocialLink {
                label: format!("Social{idx}{}", "x".repeat(30)),
                url: format!("https://example.com/{}", "y".repeat(70)),
            })
            .collect();
        let info = FavCardInfo {
            nickname: "n".repeat(120),
            agency: "g".repeat(120),
            hobby: "h".repeat(120),
            socials: long_socials,
            ..Default::default()
        };
        let (text, _) = render_favorite_card(
            &fav,
            1,
            1,
            Some(&info),
            "date",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
            &store,
            &tf,
        );
        assert!(text.chars().count() >= 1024);
        assert!(!favorite_card_caption_fits(&text));
        assert!(text.contains("detail_nickname:"));
        assert!(text.contains("<b>ui_section_socials</b>"));
        assert!(text.ends_with("fav_card_added:2026-05-01"));
    }

    // ----- favorites index / local search -----

    fn fav_list(count: usize) -> Vec<FavoriteEntry> {
        (0..count)
            .map(|idx| FavoriteEntry {
                actress_name: format!("Actress {idx:03}"),
                created_at: Some(format!("2026-01-01 00:00:{:02}", idx % 60)),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn index_page_layout_numbers_and_callbacks() {
        let list = fav_list(23);
        let (text, page, kb) = format_favorites_index(&list, 1, "date", &tf);
        assert_eq!(page, 1);
        assert_eq!(
            text,
            "<b>fav_list_title</b>\n<i>fav_total:23 · fav_page_info:1/3</i>\n\n<b>01</b>  <code>Actress 000</code>\n\n<b>02</b>  <code>Actress 001</code>\n\n<b>03</b>  <code>Actress 002</code>\n\n<b>04</b>  <code>Actress 003</code>\n\n<b>05</b>  <code>Actress 004</code>\n\n<b>06</b>  <code>Actress 005</code>\n\n<b>07</b>  <code>Actress 006</code>\n\n<b>08</b>  <code>Actress 007</code>\n\n<b>09</b>  <code>Actress 008</code>\n\n<b>10</b>  <code>Actress 009</code>\n\n<i>fav_index_hint</i>"
        );
        assert!(!text.contains("<h3>") && !text.contains("<p>") && !text.contains("<footer>"));
        let rows = &kb.inline_keyboard;
        assert_eq!(rows.len(), 5, "2 number rows + pager + actions + bottom");
        assert_eq!(rows[0].len(), 5);
        assert_eq!(rows[1].len(), 5);
        let labels: Vec<&str> = rows[0].iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["01", "02", "03", "04", "05"]);
        let labels: Vec<&str> = rows[1].iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["06", "07", "08", "09", "10"]);
        assert_eq!(
            rows[0][0].callback_data.as_deref(),
            Some("nav:page:favlist:page:1:sort:date")
        );
        assert_eq!(
            rows[1][4].callback_data.as_deref(),
            Some("nav:page:favlist:page:10:sort:date")
        );
        // Page 1 has no "previous" button, only next.
        assert_eq!(rows[2].len(), 1);
        assert_eq!(rows[2][0].text, "fav_page_next");
        assert_eq!(
            rows[2][0].callback_data.as_deref(),
            Some("nav:page:favindex:page:2:sort:date")
        );
        // Actions: search (primary) + sort cycle, then back + menu.
        assert_eq!(rows[3][0].text, "fav_search_again_btn");
        assert_eq!(rows[3][0].callback_data.as_deref(), Some("hub:favsearch"));
        assert_eq!(rows[3][0].style.as_deref(), Some("primary"));
        assert_eq!(rows[3][1].text, "sort_label:sort_date:date");
        assert_eq!(
            rows[3][1].callback_data.as_deref(),
            Some("nav:page:favindex:page:1:sort:name")
        );
        assert_eq!(rows[4][0].text, "nav_back_collection");
        assert_eq!(rows[4][0].callback_data.as_deref(), Some("hub:collection"));
        assert_eq!(rows[4][1].text, "nav_menu");
        assert_eq!(rows[4][1].callback_data.as_deref(), Some("nav:page:menu"));
        assert_eq!(
            kb.inline_keyboard
                .iter()
                .flatten()
                .filter(|b| b.style.as_deref() == Some("primary"))
                .count(),
            1
        );

        // Page 2 continues global numbering (11..20) and has both pager buttons.
        let (text, page, kb) = format_favorites_index(&list, 2, "date", &tf);
        assert_eq!(page, 2);
        assert!(text.contains("fav_page_info:2/3"), "{text}");
        assert!(
            text.contains("<b>11</b>  <code>Actress 010</code>"),
            "{text}"
        );
        assert!(
            text.contains("<b>20</b>  <code>Actress 019</code>"),
            "{text}"
        );
        assert!(!text.contains("<b>21</b>"), "{text}");
        let rows = &kb.inline_keyboard;
        assert_eq!(rows[0][0].text, "11");
        assert_eq!(
            rows[0][0].callback_data.as_deref(),
            Some("nav:page:favlist:page:11:sort:date")
        );
        assert_eq!(rows[1][4].text, "20");
        assert_eq!(rows[2].len(), 2);
        assert_eq!(rows[2][0].text, "fav_page_prev");
        assert_eq!(
            rows[2][0].callback_data.as_deref(),
            Some("nav:page:favindex:page:1:sort:date")
        );
        assert_eq!(rows[2][1].text, "fav_page_next");
        assert_eq!(
            rows[2][1].callback_data.as_deref(),
            Some("nav:page:favindex:page:3:sort:date")
        );

        // Last page: 3 entries -> one trimmed number row (still 5 columns max).
        let (text, page, kb) = format_favorites_index(&list, 99, "name", &tf);
        assert_eq!(page, 3);
        assert!(
            text.contains("<b>21</b>  <code>Actress 020</code>"),
            "{text}"
        );
        assert!(
            text.contains("<b>23</b>  <code>Actress 022</code>"),
            "{text}"
        );
        let rows = &kb.inline_keyboard;
        assert_eq!(rows[0].len(), 3);
        assert_eq!(rows[0][2].text, "23");
        assert_eq!(
            rows[0][2].callback_data.as_deref(),
            Some("nav:page:favlist:page:23:sort:name")
        );
        assert_eq!(rows[1][0].text, "fav_page_prev");
        assert_eq!(rows[1].len(), 1, "no next page on the last page");
        assert_eq!(rows[2][1].text, "sort_label:sort_name:name");
        assert_eq!(
            rows[2][1].callback_data.as_deref(),
            Some("nav:page:favindex:page:1:sort:recent")
        );
    }

    #[test]
    fn index_single_page_omits_pager_and_escapes_names() {
        let list = vec![
            FavoriteEntry {
                actress_name: "<b>A & B</b>".to_string(),
                ..Default::default()
            },
            FavoriteEntry {
                actress_name: "B Actress".to_string(),
                ..Default::default()
            },
        ];
        let (text, page, kb) = format_favorites_index(&list, 1, "date", &tf);
        assert_eq!(page, 1);
        assert!(
            text.starts_with("<b>fav_list_title</b>\n<i>fav_total:2</i>\n\n"),
            "{text}"
        );
        assert!(!text.contains("fav_page_info"), "{text}");
        assert!(
            text.contains("<b>01</b>  <code>&lt;b&gt;A &amp; B&lt;/b&gt;</code>"),
            "{text}"
        );
        assert!(!text.contains("<b>A & B</b>"));
        let rows = &kb.inline_keyboard;
        assert_eq!(rows.len(), 3, "one number row + actions + bottom");
        assert_eq!(rows[0].len(), 2);
        assert_eq!(rows[0][0].text, "01");
        assert_eq!(rows[0][1].text, "02");
        // Unknown sort falls back to date, including the next-page sort.
        let (_, _, kb) = format_favorites_index(&list, 1, "bogus", &tf);
        assert_eq!(kb.inline_keyboard[1][1].text, "sort_label:sort_date:date");
        assert_eq!(
            kb.inline_keyboard[1][1].callback_data.as_deref(),
            Some("nav:page:favindex:page:1:sort:name")
        );
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:favlist:page:1:sort:date")
        );
        // Out-of-range pages clamp to 1.
        let (_, page, _) = format_favorites_index(&list, 0, "date", &tf);
        assert_eq!(page, 1);
        let (_, page, _) = format_favorites_index(&list, 7, "date", &tf);
        assert_eq!(page, 1);
        // Empty list renders the empty text and no keyboard.
        let (text, page, kb) = format_favorites_index(&[], 1, "date", &tf);
        assert_eq!(text, "fav_empty");
        assert_eq!(page, 1);
        assert!(kb.inline_keyboard.is_empty());
    }

    #[test]
    fn page_helpers_sort_cycle_and_215_entries() {
        assert_eq!(fav_total_pages(0), 1);
        assert_eq!(fav_total_pages(10), 1);
        assert_eq!(fav_total_pages(11), 2);
        assert_eq!(fav_total_pages(215), 22);
        assert_eq!(next_fav_sort("date"), "name");
        assert_eq!(next_fav_sort("name"), "recent");
        assert_eq!(next_fav_sort("recent"), "date");
        assert_eq!(next_fav_sort("bogus"), "name");
        assert_eq!(normalize_fav_sort("bogus"), "date");

        let list = fav_list(215);
        let (text, page, kb) = format_favorites_index(&list, 22, "date", &tf);
        assert_eq!(page, 22);
        assert!(
            text.contains("<i>fav_total:215 · fav_page_info:22/22</i>"),
            "{text}"
        );
        assert!(
            text.contains("<b>211</b>  <code>Actress 210</code>"),
            "{text}"
        );
        assert!(
            text.contains("<b>215</b>  <code>Actress 214</code>"),
            "{text}"
        );
        assert_eq!(kb.inline_keyboard[0][0].text, "211");
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:favlist:page:211:sort:date")
        );
        assert_eq!(kb.inline_keyboard[1][0].text, "fav_page_prev");
        assert_eq!(kb.inline_keyboard[1].len(), 1);
    }

    #[test]
    fn search_prompt_is_rich_with_total_and_cancel() {
        let (text, kb) = format_fav_search_prompt(128, &tf);
        assert_eq!(
            text,
            "<h3>fav_search_title</h3>\n\n<p>fav_search_prompt:128</p>\n\n<footer>fav_search_prompt_hint</footer>"
        );
        assert_eq!(kb.inline_keyboard.len(), 1);
        assert_eq!(kb.inline_keyboard[0][0].text, "search_cancel_btn");
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("hub:favsearchcancel")
        );
    }

    #[test]
    fn local_search_matches_name_alias_nickname_case_insensitively() {
        let list = vec![
            FavoriteEntry {
                actress_name: "三上悠亚".to_string(),
                ..Default::default()
            },
            FavoriteEntry {
                actress_name: "河北彩花".to_string(),
                actress_data: Some(serde_json::json!({
                    "extra_info": {
                        "aliases": ["Saika Kawakita", "彩色"],
                        "nickname": "Kawa-chan"
                    }
                })),
                ..Default::default()
            },
            FavoriteEntry {
                actress_name: "Yua Mikami".to_string(),
                actress_data: Some(serde_json::json!({"nickname": "Mikamin"})),
                ..Default::default()
            },
        ];
        // Name match (Chinese), global position preserved.
        let hits = filter_favorites_local(&list, "彩");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, 2);
        assert_eq!(hits[0].1.actress_name, "河北彩花");
        // Alias, case-insensitive.
        let hits = filter_favorites_local(&list, "saika");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, 2);
        // Nickname, case-insensitive.
        let hits = filter_favorites_local(&list, "MIKAMIN");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, 3);
        // Plain name, multiple hits keep global order.
        let hits = filter_favorites_local(&list, "yu");
        assert_eq!(
            hits.iter().map(|(pos, _)| *pos).collect::<Vec<_>>(),
            vec![3]
        );
        let hits = filter_favorites_local(&list, "a");
        let positions: Vec<usize> = hits.iter().map(|(pos, _)| *pos).collect();
        assert_eq!(positions, vec![2, 3]);
        // NFKC: full-width input matches ASCII alias.
        let hits = filter_favorites_local(&list, "ＳＡＩＫＡ");
        assert_eq!(hits.len(), 1);
        // No match / empty needle.
        assert!(filter_favorites_local(&list, "zzz").is_empty());
        assert!(filter_favorites_local(&list, "  ").is_empty());
    }

    #[test]
    fn search_keyword_normalization_trims_and_caps() {
        assert_eq!(normalize_fav_search_keyword("   "), None);
        assert_eq!(
            normalize_fav_search_keyword(" 彩 "),
            Some(("彩".to_string(), "彩".to_string()))
        );
        let long = "a".repeat(120);
        let (display, needle) = normalize_fav_search_keyword(&long).unwrap();
        assert_eq!(display.chars().count(), FAV_SEARCH_KEYWORD_MAX);
        assert_eq!(needle.chars().count(), FAV_SEARCH_KEYWORD_MAX);
        let (display, needle) = normalize_fav_search_keyword("ＡＢＣ").unwrap();
        assert_eq!(display, "ＡＢＣ");
        assert_eq!(needle, "abc");
    }

    #[test]
    fn search_results_page_numbers_and_global_callbacks() {
        let list = fav_list(25);
        let matches: Vec<(usize, FavoriteEntry)> = list
            .iter()
            .enumerate()
            .filter(|(idx, _)| idx % 2 == 0)
            .map(|(idx, fav)| (idx + 1, fav.clone()))
            .collect();
        assert_eq!(matches.len(), 13);
        let signed = |prefix: &str, payload: &str| format!("act:{prefix}:{payload}");
        let (text, page, kb) =
            format_fav_search_results("Act<e>&", &matches, 1, "date", &signed, &tf);
        assert_eq!(page, 1);
        assert!(
            text.starts_with("<b>fav_search_title</b>\nfav_search_query:Act&lt;e&gt;&amp;"),
            "{text}"
        );
        // Query display is escaped.
        assert!(
            text.contains("fav_search_query:Act&lt;e&gt;&amp;"),
            "{text}"
        );
        assert!(text.contains("<i>fav_search_matches:13/1/2</i>"), "{text}");
        assert!(
            text.contains("<b>01</b>  <code>Actress 000</code>"),
            "{text}"
        );
        assert!(
            text.contains("<b>10</b>  <code>Actress 018</code>"),
            "{text}"
        );
        assert!(text.ends_with("<i>fav_index_hint</i>"), "{text}");
        assert!(!text.contains("<h3>") && !text.contains("<p>") && !text.contains("<footer>"));
        let rows = &kb.inline_keyboard;
        // 13 matches -> 2 number rows of 5, page 1 rows: 5 + 5; pager; actions; bottom.
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].len(), 5);
        assert_eq!(rows[1].len(), 5);
        assert_eq!(rows[0][0].text, "01");
        // Row 01 is global position 1 -> nav favlist page 1.
        assert_eq!(
            rows[0][0].callback_data.as_deref(),
            Some("nav:page:favlist:page:1:sort:date")
        );
        assert_eq!(rows[0][1].text, "02");
        // Row 02 is global position 3 -> nav favlist page 3.
        assert_eq!(
            rows[0][1].callback_data.as_deref(),
            Some("nav:page:favlist:page:3:sort:date")
        );
        assert_eq!(rows[1][4].text, "10");
        assert_eq!(
            rows[1][4].callback_data.as_deref(),
            Some("nav:page:favlist:page:19:sort:date")
        );
        // Pager uses signed favfind payload "query|page".
        assert_eq!(rows[2].len(), 1);
        assert_eq!(rows[2][0].text, "fav_page_next");
        assert_eq!(
            rows[2][0].callback_data.as_deref(),
            Some("act:favfind:Act<e>&|2")
        );
        assert_eq!(rows[3][0].text, "fav_search_again");
        assert_eq!(rows[3][0].callback_data.as_deref(), Some("hub:favsearch"));
        assert_eq!(rows[3][0].style.as_deref(), Some("primary"));
        assert_eq!(rows[3][1].text, "fav_index_btn");
        assert_eq!(
            rows[3][1].callback_data.as_deref(),
            Some("nav:page:favindex:page:1:sort:date")
        );
        assert_eq!(rows[4][0].text, "fav_search_global");
        assert_eq!(
            rows[4][0].callback_data.as_deref(),
            Some("act:search:Act<e>&")
        );
        assert_eq!(rows[4][1].text, "nav_menu");

        // Page 2: local numbering restarts at 11, callbacks stay global (21..23).
        let (text, page, kb) = format_fav_search_results("x", &matches, 2, "date", &signed, &tf);
        assert_eq!(page, 2);
        assert!(text.contains("<i>fav_search_matches:13/2/2</i>"), "{text}");
        assert!(
            text.contains("<b>11</b>  <code>Actress 020</code>"),
            "{text}"
        );
        assert!(
            text.contains("<b>13</b>  <code>Actress 024</code>"),
            "{text}"
        );
        let rows = &kb.inline_keyboard;
        assert_eq!(rows[0].len(), 3);
        assert_eq!(rows[0][0].text, "11");
        assert_eq!(
            rows[0][0].callback_data.as_deref(),
            Some("nav:page:favlist:page:21:sort:date")
        );
        assert_eq!(rows[0][2].text, "13");
        assert_eq!(
            rows[0][2].callback_data.as_deref(),
            Some("nav:page:favlist:page:25:sort:date")
        );
        assert_eq!(rows[1].len(), 1);
        assert_eq!(rows[1][0].text, "fav_page_prev");
        assert_eq!(rows[1][0].callback_data.as_deref(), Some("act:favfind:x|1"));

        // Single page omits the page counter and the pager row.
        let single = &matches[..3];
        let (text, _, kb) = format_fav_search_results("x", single, 1, "date", &signed, &tf);
        assert!(text.contains("<i>fav_total:3</i>"), "{text}");
        assert!(!text.contains("fav_search_matches"), "{text}");
        assert_eq!(kb.inline_keyboard.len(), 3, "number row + actions + bottom");
        assert_eq!(kb.inline_keyboard[0].len(), 3);

        // Out-of-range page clamps to the last page.
        let (_, page, _) = format_fav_search_results("x", &matches, 99, "date", &signed, &tf);
        assert_eq!(page, 2);
    }

    #[test]
    fn search_empty_result_card_has_actions_without_number_grid() {
        let signed = |prefix: &str, payload: &str| format!("act:{prefix}:{payload}");
        let (text, page, kb) = format_fav_search_results("<x>", &[], 1, "date", &signed, &tf);
        assert_eq!(page, 1);
        assert_eq!(
            text,
            "<b>fav_search_title</b>\nfav_search_query:&lt;x&gt;\n\n<i>fav_search_empty</i>\n<i>fav_search_empty_hint</i>"
        );
        assert!(!text.contains("<code>") || !text.contains("<code>Actress"));
        let rows = &kb.inline_keyboard;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0].text, "fav_search_again");
        assert_eq!(rows[0][0].callback_data.as_deref(), Some("hub:favsearch"));
        assert_eq!(rows[0][0].style.as_deref(), Some("primary"));
        assert_eq!(rows[0][1].text, "fav_index_btn");
        assert_eq!(
            rows[0][1].callback_data.as_deref(),
            Some("nav:page:favindex:page:1:sort:date")
        );
        assert_eq!(rows[1][0].text, "fav_search_global");
        assert_eq!(rows[1][0].callback_data.as_deref(), Some("act:search:<x>"));
        assert_eq!(rows[1][1].text, "nav_menu");
        assert_eq!(rows[1][1].callback_data.as_deref(), Some("nav:page:menu"));
    }

    #[test]
    fn search_global_payload_replaces_pipe_so_search_action_is_not_truncated() {
        let signed = |prefix: &str, payload: &str| format!("act:{prefix}:{payload}");
        let matches = vec![(
            3,
            FavoriteEntry {
                actress_name: "A|B".to_string(),
                ..Default::default()
            },
        )];
        // The displayed keyword keeps the '|' (escaped in HTML), but the global
        // search payload replaces it so `search_action`'s split('|') gets it whole.
        let (text, _, kb) = format_fav_search_results("a|b", &matches, 1, "date", &signed, &tf);
        assert!(text.contains("fav_search_query:a|b"), "{text}");
        let rows = &kb.inline_keyboard;
        let global = rows
            .iter()
            .flatten()
            .find(|b| b.text == "fav_search_global")
            .unwrap();
        let data = global.callback_data.as_deref().unwrap();
        assert_eq!(data, "act:search:a b");
        assert!(!data["act:".len()..].contains('|'), "{data}");
        // The favfind pager payload keeps the raw query (rsplit_once('|') is safe).
        let many: Vec<(usize, FavoriteEntry)> = (1..=12)
            .map(|idx| {
                (
                    idx,
                    FavoriteEntry {
                        actress_name: format!("N{idx}"),
                        ..Default::default()
                    },
                )
            })
            .collect();
        let (_, _, kb) = format_fav_search_results("q|w", &many, 1, "date", &signed, &tf);
        let next = kb
            .inline_keyboard
            .iter()
            .flatten()
            .find(|b| b.text == "fav_page_next")
            .unwrap();
        assert_eq!(next.callback_data.as_deref(), Some("act:favfind:q|w|2"));
        assert_eq!("q|w|2".rsplit_once('|'), Some(("q|w", "2")));
    }
}
