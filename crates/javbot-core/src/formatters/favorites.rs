use crate::callback::CallbackStore;
use crate::formatters::ui::{DIVIDER, TranslateFn};
use crate::models::FavoriteEntry;
use crate::telegram::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use crate::util::html::escape_html;
use crate::util::{nav, timefmt};
use chrono::{NaiveDate, NaiveDateTime};
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashMap;

const NEW_WORK_BADGE_DAYS: i64 = 14;
const ALIAS_MAX: usize = 40;
const DATE_FORMATS: [&str; 3] = ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d", "%Y/%m/%d"];
const SORT_CYCLE: [&str; 3] = ["date", "name", "recent"];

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
    pub links: Vec<(String, String)>,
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
        Some(parsed) => format!("🎂 {}", parsed.format("%Y-%m-%d")),
        None => format!("🎂 {}", escape_html(text)),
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
            info.latest_work_date
                .chars()
                .skip(5)
                .take(5)
                .collect::<String>()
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

    let mut lines = vec![
        format!(
            "👩 <b>{}</b>  <i>{}</i>",
            name,
            t("fav_position", &[&position.to_string(), &total.to_string()],)
        ),
        DIVIDER.to_string(),
    ];

    if is_birthday_today(&info.birth_date, today) {
        lines.push(t("fav_card_badge_birthday", &[]));
    }
    if let Some(days) = days_since(&info.latest_work_date, today)
        && (0..=NEW_WORK_BADGE_DAYS).contains(&days)
    {
        lines.push(t("fav_card_badge_new_work", &[&days.to_string()]));
    }

    let alias = primary_alias(&fav.actress_name, &info.aliases);
    if !alias.is_empty() {
        lines.push(format!("✨ {}", escape_html(&alias)));
    }

    let age = age_on(&info.birth_date, today);
    let vitals = segments(&[
        birth_segment(&info.birth_date),
        match age {
            Some(age) => t("fav_card_age", &[&age.to_string()]),
            None => String::new(),
        },
        height_segment(&info.height),
        if !info.cup.is_empty() {
            t("fav_seg_cup", &[&escape_html(&info.cup)])
        } else {
            String::new()
        },
        if !info.birthplace.is_empty() {
            format!("📍 {}", escape_html(&info.birthplace))
        } else {
            String::new()
        },
    ]);
    if !vitals.is_empty() {
        lines.push(vitals);
    }

    let body = segments(&[
        if !info.measurements.is_empty() {
            format!("📐 {}", escape_html(&info.measurements))
        } else {
            String::new()
        },
        if !info.blood_type.is_empty() {
            format!(
                "🩸 {}",
                t("fav_seg_blood", &[&escape_html(&info.blood_type)])
            )
        } else {
            String::new()
        },
    ]);
    if !body.is_empty() {
        lines.push(body);
    }

    let career = segments(&[
        if !info.debut.is_empty() {
            format!("🎬 {}", t("fav_seg_debut", &[&escape_html(&info.debut)]))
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
        Some(count) if count != 0 => {
            format!("📰 {}", t("fav_card_works_line", &[&count.to_string()]))
        }
        _ => String::new(),
    };
    let works = segments(&[work_count_segment, latest_work_segment(info, t)]);
    if !works.is_empty() {
        lines.push(works);
    }

    if !created.is_empty() && !last_query.is_empty() {
        lines.push(t("fav_card_meta", &[&created, &last_query]));
    } else if !created.is_empty() {
        lines.push(t("fav_card_added", &[&created]));
    }

    (
        lines.join("\n"),
        build_keyboard(fav, position, total, sort, info, callback, t),
    )
}

fn build_keyboard(
    fav: &FavoriteEntry,
    position: usize,
    total: usize,
    sort: &str,
    info: &FavCardInfo,
    callback: &CallbackStore,
    t: TranslateFn<'_>,
) -> InlineKeyboardMarkup {
    let mut nav_row: Vec<InlineKeyboardButton> = Vec::new();
    if position > 1 {
        nav_row.push(InlineKeyboardButton::callback(
            "◀️",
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
            "▶️",
            nav::encode_nav(
                "favlist",
                &[("page", &(position + 1).to_string()), ("sort", sort)],
            ),
        ));
    }
    let mut keyboard: Vec<Vec<InlineKeyboardButton>> = vec![nav_row];

    let links: Vec<InlineKeyboardButton> = info
        .links
        .iter()
        .take(3)
        .filter(|(_, url)| url.starts_with("http"))
        .map(|(label, url)| InlineKeyboardButton::url(label.clone(), url.clone()))
        .collect();
    if !links.is_empty() {
        keyboard.push(links);
    }

    let next_sort = match SORT_CYCLE.iter().position(|item| *item == sort) {
        Some(index) => SORT_CYCLE[(index + 1) % SORT_CYCLE.len()],
        None => "date",
    };
    keyboard.push(vec![
        InlineKeyboardButton::callback(
            t("fav_card_unfav", &[]),
            callback.act_callback_data(
                "unfavnow",
                &format!("{}|{}|{}", fav.actress_name, position, sort),
            ),
        ),
        InlineKeyboardButton::callback(
            format!("↕️{}", t(&format!("sort_{sort}"), &[sort])),
            nav::encode_nav("favlist", &[("page", "1"), ("sort", next_sort)]),
        ),
        InlineKeyboardButton::callback(t("nav_menu", &[]), nav::encode_nav("menu", &[])),
    ]);
    InlineKeyboardMarkup::new(keyboard)
}

pub fn looks_like_av_id(text: &str) -> bool {
    let query = text.trim().to_uppercase();
    AV_ID_RE.is_match(&query)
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
            links: vec![
                ("X/Twitter".to_string(), "https://x.com/a".to_string()),
                ("Instagram".to_string(), "https://i.com/a".to_string()),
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
            text.starts_with("👩 <b>青空ひかり</b>  <i>fav_position:1/3</i>\n━━━━━━━━━━━━━━━━")
        );
        assert!(text.contains("fav_card_badge_birthday"));
        assert!(text.contains("fav_card_badge_new_work:2"));
        assert!(text.contains("✨ Aozora Hikari"));
        assert!(
            text.contains("🎂 1999-12-07 · fav_card_age:27 · 153 cm · fav_seg_cup:D · 📍 愛知県")
        );
        assert!(text.contains("📐 85 - 58 - 83 cm · 🩸 fav_seg_blood:A"));
        assert!(text.contains("🎬 fav_seg_debut:2015 · fav_seg_active:2015-2023"));
        assert!(text.contains("📰 fav_card_works_line:126 · fav_card_latest:SSIS-999 · 12-05"));
        assert!(text.contains("fav_card_added:2026-11-02"));
        assert_eq!(kb.inline_keyboard.len(), 3);
        assert_eq!(kb.inline_keyboard[0].len(), 3);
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
        let urls: Vec<&str> = kb.inline_keyboard[1]
            .iter()
            .map(|b| b.url.as_deref().unwrap())
            .collect();
        assert_eq!(
            urls,
            vec!["https://x.com/a", "https://i.com/a", "https://w.org/a"]
        );
        let bottom = kb.inline_keyboard.last().unwrap();
        assert!(
            bottom[0]
                .callback_data
                .as_deref()
                .unwrap()
                .starts_with("act:unfavnow:")
        );
        assert_eq!(
            bottom[1].callback_data.as_deref(),
            Some("nav:page:favlist:page:1:sort:name")
        );
        assert_eq!(bottom[2].callback_data.as_deref(), Some("nav:page:menu"));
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
        assert_eq!(
            kb2.inline_keyboard.last().unwrap()[1]
                .callback_data
                .as_deref(),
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
        assert!(text.contains("fav_card_age:27"));
        assert!(text.contains("🎂 1999-12-07"));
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
        assert!(!text.contains("🎂"));
        assert!(!text.contains("📐"));
        assert!(!text.contains("🎬"));
        assert!(!text.contains("📰"));
    }
}
