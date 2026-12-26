use crate::callback::CallbackStore;
use crate::formatters::detail::format_profile_detail;
use crate::formatters::ui::TranslateFn;
use crate::formatters::works::work_source_url;
use crate::models::{ActressProfile, SocialLink};
use crate::telegram::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use crate::util::html::{escape_html, escape_html_attr};
use crate::util::{nav, timefmt};
use chrono::NaiveDate;
use url::Url;

const SOCIAL_LABEL_MAX: usize = 24;
const SOCIAL_HANDLE_MAX: usize = 32;
const SOCIAL_PATH_MAX: usize = 48;
/// Maximum inline social entries shown per profile or favorite card.
pub const SOCIAL_DISPLAY_LIMIT: usize = 8;

fn esc(value: Option<&str>) -> String {
    match value {
        Some(text) if !text.is_empty() => escape_html(text),
        _ => String::new(),
    }
}

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn truncate_chars(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= limit {
        trimmed.to_string()
    } else {
        format!("{}…", take_chars(trimmed, limit.saturating_sub(1)))
    }
}

/// Return the trimmed URL only when it is an absolute http(s) URL with a host.
pub fn valid_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|ch| ch.is_whitespace()) {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if parsed.host_str().is_none_or(|host| host.is_empty()) {
        return None;
    }
    Some(trimmed.to_string())
}

fn is_handle_host(host: &str, domain: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    host == domain || host.ends_with(&format!(".{domain}"))
}

fn social_handle(parsed: &Url) -> String {
    let raw_host = parsed.host_str().unwrap_or("").trim().trim_end_matches('.');
    let host = raw_host.to_ascii_lowercase();
    let is_handle = is_handle_host(&host, "x.com")
        || is_handle_host(&host, "twitter.com")
        || is_handle_host(&host, "instagram.com");
    if is_handle
        && let Some(handle) = parsed
            .path_segments()
            .and_then(|mut segments| segments.next())
            .map(|segment| segment.trim().trim_start_matches('@').trim())
            .filter(|handle| !handle.is_empty())
    {
        return format!("@{}", truncate_chars(handle, SOCIAL_HANDLE_MAX - 1));
    }
    let host_display = raw_host.strip_prefix("www.").unwrap_or(raw_host);
    let path = parsed.path().trim().trim_end_matches('/');
    let display = if path.is_empty() || path == "/" {
        host_display.to_string()
    } else {
        format!("{host_display}{path}")
    };
    truncate_chars(&display, SOCIAL_PATH_MAX)
}

/// Render one social link inline as `platform · @handle` (or `platform · host/path`).
///
/// Only http(s) URLs become anchors; otherwise the escaped label is shown as plain
/// text so no user-controlled URL reaches an `href`.
pub fn format_social_entry(social: &SocialLink) -> Option<String> {
    let raw_label = social.label.trim();
    let Some((url, parsed)) = valid_http_url(&social.url).and_then(|url| {
        let parsed = Url::parse(&url).ok()?;
        Some((url, parsed))
    }) else {
        let label = truncate_chars(raw_label, SOCIAL_LABEL_MAX);
        return if label.is_empty() {
            None
        } else {
            Some(escape_html(&label))
        };
    };
    let handle = social_handle(&parsed);
    let label = if raw_label.is_empty() {
        truncate_chars(
            parsed.host_str().unwrap_or("").trim().trim_end_matches('.'),
            SOCIAL_LABEL_MAX,
        )
    } else {
        truncate_chars(raw_label, SOCIAL_LABEL_MAX)
    };
    let anchor_text = if label.is_empty() {
        escape_html(&handle)
    } else if handle.is_empty() {
        escape_html(&label)
    } else if label
        .trim_start_matches('@')
        .eq_ignore_ascii_case(handle.trim_start_matches('@'))
    {
        escape_html(&handle)
    } else {
        format!("{} · {}", escape_html(&label), escape_html(&handle))
    };
    Some(format!(
        "<a href=\"{}\">{}</a>",
        escape_html_attr(&url),
        anchor_text
    ))
}

/// Render all available socials inline (capped at [`SOCIAL_DISPLAY_LIMIT`]).
pub fn render_socials_inline(socials: &[SocialLink]) -> String {
    socials
        .iter()
        .filter_map(format_social_entry)
        .take(SOCIAL_DISPLAY_LIMIT)
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Render labelled http(s) links inline; unsafe or empty entries are dropped.
pub fn render_link_entries(links: &[(String, String)], limit: usize) -> String {
    links
        .iter()
        .filter_map(|(label, url)| {
            let url = valid_http_url(url)?;
            let label = truncate_chars(label, 32);
            if label.is_empty() {
                return None;
            }
            Some(format!(
                "<a href=\"{}\">{}</a>",
                escape_html_attr(&url),
                escape_html(&label)
            ))
        })
        .take(limit)
        .collect::<Vec<_>>()
        .join(" · ")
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
        let mut lines = vec![t("search_no_result", &[&query])];
        if let Some(suggestions) = profile.suggestions.as_ref().filter(|v| !v.is_empty()) {
            lines.push(String::new());
            lines.push(format!("<b>{}</b>", t("search_suggestions", &[])));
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
    // Title-first: an emoji-prefixed `<b>` line; `profile_title` already carries 👩.
    let title_line = if star_name.is_empty() {
        format!("<b>{}</b>", t("profile_title", &[]))
    } else {
        format!("<b>👩 {star_name}</b>")
    };
    let mut lines = vec![title_line];
    if !star_id.is_empty() {
        lines.push(format!(
            "{}  <code>{}</code>",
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
    if let Some(wiki_url) = profile.wiki_url.as_deref().and_then(valid_http_url) {
        let title = esc(profile
            .wiki_title
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(profile.star_name.as_deref()));
        lines_links_push_wiki(&mut links, &wiki_url, &title, t);
    }
    if let Some(catalog_url) = work_source_url(profile.catalog_url.as_deref().unwrap_or("")) {
        links.push(format!(
            "<a href=\"{}\">{}</a>",
            escape_html_attr(&catalog_url),
            t("profile_catalog", &[])
        ));
    }
    if !links.is_empty() {
        lines.push(String::new());
        lines.push(format!("<b>{}</b>", t("ui_section_links", &[])));
        lines.push(links.join(" · "));
    }

    if let Some(socials) = profile
        .extra_info
        .as_ref()
        .map(|extra| render_socials_inline(&extra.socials))
        .filter(|rendered| !rendered.is_empty())
    {
        lines.push(String::new());
        lines.push(format!("<b>{}</b>", t("ui_section_socials", &[])));
        lines.push(socials);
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
        // `收藏`/`已收藏` is the positive (or active) action; `最新作品` is the one
        // primary action on a profile card.
        result_keyboard.push(vec![
            InlineKeyboardButton::callback(fav_text, fav_cb).with_style("success"),
            InlineKeyboardButton::callback(t("profile_latest_works", &[]), works_cb)
                .with_style("primary"),
        ]);
        let menu_button =
            InlineKeyboardButton::callback(t("nav_menu", &[]), nav::encode_nav("menu", &[]));
        if let Some(back) = back_nav.filter(|b| !b.is_empty()) {
            result_keyboard.push(vec![
                InlineKeyboardButton::callback(t("nav_back", &[]), back),
                menu_button,
            ]);
        } else {
            result_keyboard.push(vec![menu_button]);
        }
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
            "tag_search" => "搜索",
            "tag_profile" => "女优档案",
            "search_no_result" => "<b>❌ 未找到</b>  <code>{}</code>",
            "search_suggestions" => "建议",
            "search_click_button" => "点击按钮",
            "search_try_full_name" => "尝试全名",
            "search_usage" => "用法",
            "nav_menu" => "菜单",
            "nav_back" => "返回",
            "profile_title" => "女优",
            "profile_id" => "🆔 编号",
            "profile_match" => "匹配：",
            "profile_wiki" => "维基",
            "profile_catalog" => "目录",
            "ui_section_links" => "相关链接",
            "ui_section_socials" => "社媒",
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
        assert!(
            text.starts_with("<b>❌ 未找到</b>  <code>&lt;query&gt;</code>"),
            "{text}"
        );
        assert!(!text.contains("〔"), "{text}");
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
                    url: "https://x.com/a".to_string(),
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
        assert!(text.starts_with("<b>👩 TestActress</b>"), "{text}");
        assert!(!text.contains("〔"), "{text}");
        assert!(text.contains("🆔 编号  <code>SSIS-123</code>"), "{text}");
        assert!(text.contains(
            "<b>相关链接</b>\n<a href=\"https://wiki.test/a\">维基 · Test &lt;Title&gt;</a> · <a href=\"https://catalog.test/a\">目录</a>"
        ));
        assert!(text.contains("<b>社媒</b>\n<a href=\"https://x.com/a\">X · @a</a>"));
        assert!(!text.contains("<a href=\"https://x.com/a\">X</a>"));
        assert!(text.contains("<i>数据来源</i>"));
        assert!(text.contains("<i>查询时间 "));
        let markup = markup.unwrap();
        assert_eq!(markup.inline_keyboard.len(), 2);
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
            markup.inline_keyboard[1][1].callback_data.as_deref(),
            Some("nav:page:menu")
        );
        // 收藏 success, 最新作品 primary, back/menu default.
        assert_eq!(
            markup.inline_keyboard[0][0].style.as_deref(),
            Some("success")
        );
        assert_eq!(
            markup.inline_keyboard[0][1].style.as_deref(),
            Some("primary")
        );
        assert_eq!(markup.inline_keyboard[1][0].style, None);
        assert_eq!(markup.inline_keyboard[1][1].style, None);
    }

    #[test]
    fn favorited_profile_keeps_success_style_and_latest_works_primary() {
        let (_dir, store) = make_store("callbacks.json");
        let profile = ActressProfile {
            found: true,
            query: "TestActress".to_string(),
            star_name: Some("TestActress".to_string()),
            ..Default::default()
        };
        let (text, markup) = format_profile(
            &profile,
            Some(42),
            true,
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            None,
            &store,
            &t,
        );
        assert!(text.starts_with("<b>👩 TestActress</b>"), "{text}");
        let markup = markup.unwrap();
        assert_eq!(
            markup.inline_keyboard[0][0].style.as_deref(),
            Some("success")
        );
        assert_eq!(
            markup.inline_keyboard[0][1].style.as_deref(),
            Some("primary")
        );
        assert_eq!(markup.inline_keyboard[1][0].style, None);
    }

    #[test]
    fn socials_render_handles_other_hosts_and_unsafe_urls() {
        let socials = vec![
            SocialLink {
                label: "X/Twitter".to_string(),
                url: "https://x.com/TestUser".to_string(),
            },
            SocialLink {
                label: "Instagram".to_string(),
                url: "https://www.instagram.com/@test.user/".to_string(),
            },
            SocialLink {
                label: "YouTube".to_string(),
                url: "https://www.youtube.com/channel/abc/".to_string(),
            },
            SocialLink {
                label: "Bad".to_string(),
                url: "javascript:alert(1)".to_string(),
            },
            SocialLink {
                label: "Plain <b>".to_string(),
                url: "".to_string(),
            },
        ];
        let rendered = render_socials_inline(&socials);
        assert_eq!(
            rendered,
            "<a href=\"https://x.com/TestUser\">X/Twitter · @TestUser</a> · \
             <a href=\"https://www.instagram.com/@test.user/\">Instagram · @test.user</a> · \
             <a href=\"https://www.youtube.com/channel/abc/\">YouTube · youtube.com/channel/abc</a> · \
             Bad · Plain &lt;b&gt;"
        );
        assert!(!rendered.contains("javascript:"));
    }

    #[test]
    fn social_entry_avoids_duplicate_at_escapes_and_truncates() {
        let dup = SocialLink {
            label: "@Same".to_string(),
            url: "https://twitter.com/Same".to_string(),
        };
        assert_eq!(
            format_social_entry(&dup).as_deref(),
            Some("<a href=\"https://twitter.com/Same\">@Same</a>")
        );
        let at_path = SocialLink {
            label: "X".to_string(),
            url: "https://mobile.twitter.com/@atname".to_string(),
        };
        assert_eq!(
            format_social_entry(&at_path).as_deref(),
            Some("<a href=\"https://mobile.twitter.com/@atname\">X · @atname</a>")
        );
        let evil_label = SocialLink {
            label: "<X&>".to_string(),
            url: "https://x.com/ok".to_string(),
        };
        assert_eq!(
            format_social_entry(&evil_label).as_deref(),
            Some("<a href=\"https://x.com/ok\">&lt;X&amp;&gt; · @ok</a>")
        );
        let long = "a".repeat(80);
        let long_social = SocialLink {
            label: "X".to_string(),
            url: format!("https://x.com/{long}"),
        };
        let rendered = format_social_entry(&long_social).unwrap();
        assert!(rendered.ends_with(&format!(">X · @{}…</a>", "a".repeat(30))));
        assert!(!rendered.contains(&format!("@{}", "a".repeat(31))));
        assert!(rendered.starts_with("<a href=\"https://x.com/"));
        assert!(rendered.ends_with("</a>"));
        assert_eq!(
            format_social_entry(&SocialLink {
                label: "   ".to_string(),
                url: "javascript:void(0)".to_string(),
            }),
            None
        );
    }

    #[test]
    fn profile_caps_socials_at_eight_and_drops_unsafe_links() {
        let socials: Vec<SocialLink> = (0..10)
            .map(|idx| SocialLink {
                label: format!("S{idx}"),
                url: format!("https://example.com/u{idx}"),
            })
            .collect();
        let rendered = render_socials_inline(&socials);
        assert!(rendered.contains("S7 · example.com/u7"));
        assert!(!rendered.contains("S8"));
        assert_eq!(rendered.matches("<a href=").count(), 8);

        let (_dir, store) = make_store("callbacks.json");
        let profile = ActressProfile {
            found: true,
            query: "Q".to_string(),
            star_name: Some("Test".to_string()),
            wiki_url: Some("javascript:alert(1)".to_string()),
            catalog_url: Some("ftp://example.com/catalog".to_string()),
            extra_info: Some(WikiExtra {
                socials: vec![
                    SocialLink {
                        label: "X".to_string(),
                        url: "https://x.com/ok".to_string(),
                    },
                    SocialLink {
                        label: "Evil".to_string(),
                        url: "javascript:alert(1)".to_string(),
                    },
                ],
                ..Default::default()
            }),
            ..Default::default()
        };
        let (text, markup) = format_profile(
            &profile,
            Some(7),
            false,
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            None,
            &store,
            &t,
        );
        assert!(!text.contains("javascript:"));
        assert!(!text.contains("ftp://"));
        assert!(!text.contains("<b>相关链接</b>"));
        assert!(text.contains("<b>社媒</b>\n<a href=\"https://x.com/ok\">X · @ok</a> · Evil"));
        let markup = markup.unwrap();
        let callbacks: Vec<&str> = markup
            .inline_keyboard
            .iter()
            .flatten()
            .filter_map(|button| button.callback_data.as_deref())
            .collect();
        assert!(callbacks.contains(&"nav:page:menu"));
        assert!(
            markup
                .inline_keyboard
                .iter()
                .flatten()
                .all(|button| button.url.is_none())
        );
    }
}
