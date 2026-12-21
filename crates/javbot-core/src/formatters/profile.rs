use crate::callback::CallbackStore;
use crate::formatters::detail::format_profile_detail;
use crate::formatters::ui::{TranslateFn, page_header, section};
use crate::formatters::works::work_source_url;
use crate::models::ActressProfile;
use crate::telegram::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use crate::util::html::{escape_html, escape_html_attr};
use crate::util::{nav, timefmt};
use chrono::NaiveDate;

fn esc(value: Option<&str>) -> String {
    match value {
        Some(text) if !text.is_empty() => escape_html(text),
        _ => String::new(),
    }
}

fn esc_attr(value: Option<&str>) -> String {
    match value {
        Some(text) if !text.is_empty() => escape_html_attr(text),
        _ => String::new(),
    }
}

pub fn format_profile(
    profile: &ActressProfile,
    user_id: Option<i64>,
    is_favorite: bool,
    today: NaiveDate,
    back_nav: Option<&str>,
    callback: &CallbackStore,
    t: TranslateFn<'_>,
) -> (String, Option<InlineKeyboardMarkup>) {
    if !profile.found {
        let query = esc(Some(&profile.query));
        let mut lines = vec![
            page_header(&format!("🔍 {}", t("search_result", &[])), None),
            t("search_no_result", &[&query]),
        ];
        if let Some(suggestions) = profile.suggestions.as_ref().filter(|v| !v.is_empty()) {
            lines.push(String::new());
            lines.push(section(&t("search_suggestions", &[]), &[]));
            let mut keyboard_rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
            let mut row: Vec<InlineKeyboardButton> = Vec::new();
            for name in suggestions.iter().take(8) {
                row.push(InlineKeyboardButton::callback(
                    name.clone(),
                    callback.act_callback_data("search", name),
                ));
                if row.len() == 2 {
                    keyboard_rows.push(std::mem::take(&mut row));
                }
            }
            if !row.is_empty() {
                keyboard_rows.push(row);
            }
            keyboard_rows.push(vec![InlineKeyboardButton::callback(
                t("nav_menu", &[]),
                nav::encode_nav("menu", &[]),
            )]);
            lines.push(String::new());
            lines.push(t("search_click_button", &[]));
            return (
                lines.join("\n"),
                Some(InlineKeyboardMarkup::new(keyboard_rows)),
            );
        }
        lines.push(String::new());
        lines.push(t("search_try_full_name", &[]));
        lines.push(String::new());
        lines.push(t("search_usage", &[]));
        let rows = vec![vec![InlineKeyboardButton::callback(
            t("nav_menu", &[]),
            nav::encode_nav("menu", &[]),
        )]];
        return (lines.join("\n"), Some(InlineKeyboardMarkup::new(rows)));
    }

    let star_name = esc(profile.star_name.as_deref());
    let star_id = esc(profile.star_id.as_deref());
    let title_name = if star_name.is_empty() {
        t("profile_title", &[])
    } else {
        star_name.clone()
    };
    let mut lines = vec![page_header(&format!("👩 {title_name}"), None)];
    if !star_id.is_empty() {
        lines.push(format!(
            "<b>{}</b><code>{}</code>",
            t("profile_id", &[]),
            star_id
        ));
    }
    if let Some(matched) = profile.matched_name.as_deref()
        && !matched.is_empty()
        && matched != profile.query
    {
        lines.push(format!(
            "<i>{}{}</i>",
            t("profile_match", &[]),
            esc(Some(matched))
        ));
    }

    if let Some(details) = format_profile_detail(profile, t, today)
        && !details.is_empty()
    {
        lines.push(String::new());
        lines.push(details);
    }

    let mut links: Vec<String> = Vec::new();
    if let Some(wiki_url) = profile.wiki_url.as_deref().filter(|u| !u.is_empty()) {
        let title = esc(profile
            .wiki_title
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(profile.star_name.as_deref()));
        lines_links_push_wiki(&mut links, wiki_url, &title, t);
    }
    if let Some(catalog_url) = work_source_url(profile.catalog_url.as_deref().unwrap_or("")) {
        links.push(format!(
            "<a href=\"{}\">{}</a>",
            escape_html_attr(&catalog_url),
            t("profile_catalog", &[])
        ));
    }
    if let Some(extra) = profile.extra_info.as_ref() {
        for social in extra.socials.iter().take(6) {
            let label = esc(Some(&social.label));
            let url = esc_attr(Some(&social.url));
            if !url.is_empty() {
                links.push(format!("<a href=\"{url}\">{label}</a>"));
            }
        }
    }
    if !links.is_empty() {
        lines.push(String::new());
        lines.push(section(&t("ui_section_links", &[]), &[links.join(" · ")]));
    }

    let now = timefmt::now_str("%Y-%m-%d %H:%M:%S");
    lines.push(String::new());
    lines.push(format!("<i>{}</i>", t("bot_data_source", &[])));
    lines.push(format!("<i>{}</i>", t("bot_query_time", &[&now])));

    let mut result_keyboard: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    if user_id.is_some()
        && profile.found
        && let Some(star_name_value) = profile.star_name.as_deref().filter(|s| !s.is_empty())
    {
        let mut works_data = star_name_value.to_string();
        if let Some(back) = back_nav.filter(|b| !b.is_empty()) {
            works_data = format!("{star_name_value}|0|src={back}");
        }
        let (fav_text, fav_prefix) = if is_favorite {
            (t("profile_favorited", &[]), "unfavnow")
        } else {
            (t("profile_favorite", &[]), "favnow")
        };
        let fav_cb = callback.act_callback_data(fav_prefix, star_name_value);
        let works_cb = callback.act_callback_data("works", &works_data);
        result_keyboard.push(vec![
            InlineKeyboardButton::callback(fav_text, fav_cb),
            InlineKeyboardButton::callback(t("profile_latest_works", &[]), works_cb),
        ]);
        if let Some(back) = back_nav.filter(|b| !b.is_empty()) {
            result_keyboard.push(vec![InlineKeyboardButton::callback(
                format!("← {}", t("nav_back", &[])),
                back,
            )]);
        }
        result_keyboard.push(vec![InlineKeyboardButton::callback(
            t("nav_menu", &[]),
            nav::encode_nav("menu", &[]),
        )]);
    }
    let markup = if result_keyboard.is_empty() {
        None
    } else {
        Some(InlineKeyboardMarkup::new(result_keyboard))
    };
    (lines.join("\n"), markup)
}

fn lines_links_push_wiki(links: &mut Vec<String>, wiki_url: &str, title: &str, t: TranslateFn<'_>) {
    links.push(format!(
        "<a href=\"{}\">{} · {}</a>",
        escape_html_attr(wiki_url),
        t("profile_wiki", &[]),
        title
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MergedWork, WikiExtra};
    use std::path::PathBuf;

    fn make_store(name: &str) -> (tempfile::TempDir, CallbackStore) {
        let dir = tempfile::tempdir().unwrap();
        let path: PathBuf = dir.path().join(name);
        let store = CallbackStore::new(604_800, path).unwrap();
        (dir, store)
    }

    fn t(key: &str, args: &[&str]) -> String {
        let template = match key {
            "search_result" => "搜索结果",
            "search_no_result" => "未找到 {}",
            "search_suggestions" => "建议",
            "search_click_button" => "点击按钮",
            "search_try_full_name" => "尝试全名",
            "search_usage" => "用法",
            "nav_menu" => "菜单",
            "nav_back" => "返回",
            "profile_title" => "女优",
            "profile_id" => "编号：",
            "profile_match" => "匹配：",
            "profile_wiki" => "维基",
            "profile_catalog" => "目录",
            "ui_section_links" => "相关链接",
            "bot_data_source" => "数据来源",
            "bot_query_time" => "查询时间 {}",
            "profile_favorite" => "收藏",
            "profile_favorited" => "已收藏",
            "profile_latest_works" => "最新作品",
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
    fn not_found_with_suggestions_builds_grid_and_signed_buttons() {
        let (_dir, store) = make_store("callbacks.json");
        let profile = ActressProfile::not_found(
            "<query>",
            Some(vec!["A".to_string(), "B".to_string(), "C".to_string()]),
        );
        let (text, markup) = format_profile(
            &profile,
            Some(1),
            false,
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            None,
            &store,
            &t,
        );
        assert!(text.starts_with("<b>🔍 搜索结果</b>\n━━━━━━━━━━━━━━━━\n未找到 &lt;query&gt;"));
        assert!(text.contains("<b>建议</b>"));
        assert!(text.ends_with("点击按钮"));
        let markup = markup.unwrap();
        assert_eq!(markup.inline_keyboard.len(), 3);
        assert_eq!(markup.inline_keyboard[0].len(), 2);
        assert_eq!(markup.inline_keyboard[1].len(), 1);
        assert_eq!(
            markup.inline_keyboard[2][0].callback_data.as_deref(),
            Some("nav:page:menu")
        );
        let data = markup.inline_keyboard[0][0]
            .callback_data
            .as_deref()
            .unwrap();
        let token = data.strip_prefix("act:").unwrap();
        assert_eq!(
            store.resolve_callback("search", token, false).as_deref(),
            Some("A")
        );
    }

    #[test]
    fn found_profile_buttons_and_links() {
        let (_dir, store) = make_store("callbacks.json");
        let profile = ActressProfile {
            found: true,
            query: "TestActress".to_string(),
            star_name: Some("TestActress".to_string()),
            star_id: Some("SSIS-123".to_string()),
            wiki_url: Some("https://wiki.test/a".to_string()),
            wiki_title: Some("Test <Title>".to_string()),
            catalog_url: Some("https://catalog.test/a".to_string()),
            extra_info: Some(WikiExtra {
                socials: vec![crate::models::SocialLink {
                    label: "X".to_string(),
                    url: "https://x.test/a".to_string(),
                }],
                ..Default::default()
            }),
            latest_works: Some(vec![MergedWork {
                id: "W1".to_string(),
                date: "2024-06-15".to_string(),
                ..Default::default()
            }]),
            ..Default::default()
        };
        let (text, markup) = format_profile(
            &profile,
            Some(42),
            false,
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            Some("nav:page:favlist:page:2:sort:date"),
            &store,
            &t,
        );
        assert!(text.contains("<b>👩 TestActress</b>"));
        assert!(text.contains("<b>编号：</b><code>SSIS-123</code>"));
        assert!(text.contains("<a href=\"https://wiki.test/a\">维基 · Test &lt;Title&gt;</a>"));
        assert!(text.contains("<a href=\"https://catalog.test/a\">目录</a>"));
        assert!(text.contains("<a href=\"https://x.test/a\">X</a>"));
        assert!(text.contains("<i>数据来源</i>"));
        assert!(text.contains("<i>查询时间 "));
        let markup = markup.unwrap();
        assert_eq!(markup.inline_keyboard.len(), 3);
        let fav = markup.inline_keyboard[0][0]
            .callback_data
            .as_deref()
            .unwrap();
        assert!(fav.starts_with("act:favnow:"));
        let token = fav.strip_prefix("act:").unwrap();
        assert_eq!(
            store.resolve_callback("favnow", token, false).as_deref(),
            Some("TestActress")
        );
        let works = markup.inline_keyboard[0][1]
            .callback_data
            .as_deref()
            .unwrap();
        assert!(works.starts_with("act:works:"));
        let token = works.strip_prefix("act:").unwrap();
        assert_eq!(
            store.resolve_callback("works", token, false).as_deref(),
            Some("TestActress|0|src=nav:page:favlist:page:2:sort:date")
        );
        assert_eq!(
            markup.inline_keyboard[1][0].callback_data.as_deref(),
            Some("nav:page:favlist:page:2:sort:date")
        );
        assert_eq!(
            markup.inline_keyboard[2][0].callback_data.as_deref(),
            Some("nav:page:menu")
        );
    }
}
