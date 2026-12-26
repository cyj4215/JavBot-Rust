use crate::callback::CallbackStore;
use crate::formatters::ui::{TranslateFn, join_meta, truncate_chars};
use crate::models::MergedWork;
use crate::navigation::encode_nav;
use crate::telegram::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use crate::util::html::escape_html;
use crate::util::timefmt::fmt_date;
use once_cell::sync::Lazy;
use regex::Regex;
use url::Url;

const TITLE_MAX: usize = 200;
const UNKNOWN_DATE: &str = "未知";
const DIGEST_GROUP_ACTRESS_MAX: usize = 30;
const DIGEST_GROUP_SERIES_MAX: usize = 24;
const DIGEST_ID_MAX: usize = 24;
const DIGEST_DATE_MAX: usize = 16;
const DIGEST_TITLE_MAX: usize = 48;

static BTIH_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)btih:([0-9a-zA-Z]+)").expect("valid btih regex"));

pub fn compact_magnet(url: &str, max_len: usize) -> String {
    let url = url.trim();
    if url.chars().count() <= max_len {
        return url.to_string();
    }
    if let Some(caps) = BTIH_RE.captures(url)
        && let Some(hash) = caps.get(1)
    {
        return format!("magnet:?xt=urn:btih:{}", hash.as_str());
    }
    url.to_string()
}

fn is_valid_url(url: &str) -> bool {
    if url.is_empty() || url.chars().any(|ch| ch.is_whitespace()) {
        return false;
    }
    match Url::parse(url) {
        Ok(parsed) => {
            matches!(parsed.scheme(), "http" | "https")
                && parsed.host_str().is_some_and(|host| !host.is_empty())
        }
        Err(_) => false,
    }
}

pub fn format_push_notification(
    actress_name: &str,
    work: &MergedWork,
    callback: &CallbackStore,
    t: TranslateFn<'_>,
) -> (String, InlineKeyboardMarkup) {
    let av_id = if work.id.is_empty() {
        t("push_unknown", &[])
    } else {
        work.id.clone()
    };
    let title_raw: String = work.title.trim().chars().take(TITLE_MAX).collect();
    let date = work.date.trim();

    // Title-first: bold heading, then the work code with 🎬 and the actress
    // name with 👩 (same forms as digest/report); no shelf tag.
    let mut lines = vec![
        format!("<b>{}</b>", t("push_title", &[])),
        format!("<b>🎬 {}</b>", escape_html(&av_id)),
        format!("<b>👩 {}</b>", escape_html(actress_name)),
    ];
    if !title_raw.is_empty() {
        lines.push(format!(
            "<blockquote>{}</blockquote>",
            escape_html(&title_raw)
        ));
    }
    if !date.is_empty() && date != UNKNOWN_DATE {
        lines.push(format!("<i>📅 {}</i>", escape_html(date)));
    }

    let magnets: Vec<&crate::models::MagnetLink> = work
        .magnets
        .iter()
        .filter(|item| item.magnet.starts_with("magnet:"))
        .collect();
    if !magnets.is_empty() {
        lines.push(String::new());
        lines.push(format!("<b>{}</b>", t("push_magnet_hdr", &[])));
        lines.push(format!(
            "<code>{}</code>",
            escape_html(&compact_magnet(&magnets[0].magnet, 280))
        ));
        if magnets.len() > 1 {
            lines.push(format!(
                "<i>{}</i>",
                t("push_magnet_more", &[&(magnets.len() - 1).to_string()])
            ));
        }
    }

    let mut detail_row = vec![InlineKeyboardButton::callback(
        t("push_query_btn", &[actress_name]),
        callback.act_callback_data("favquery", actress_name),
    )];
    if !work.url.is_empty() && work.url.chars().count() <= 256 && is_valid_url(&work.url) {
        detail_row.push(InlineKeyboardButton::url(
            t("push_detail_btn", &[]),
            work.url.clone(),
        ));
    }
    let keyboard = InlineKeyboardMarkup::new(vec![
        detail_row,
        vec![InlineKeyboardButton::callback(
            t("search_magnet_for", &[&av_id]),
            callback.act_callback_data("magnet", &av_id),
        )],
    ]);

    (lines.join("\n"), keyboard)
}

#[derive(Debug, Clone)]
pub struct DigestItem {
    pub source_type: String,
    pub source_name: String,
    pub work: MergedWork,
}

/// Display date for a digest work; empty and `未知` are treated as missing.
fn digest_work_date(work: &MergedWork) -> Option<String> {
    let raw = work.date.trim();
    if raw.is_empty() || raw == UNKNOWN_DATE {
        return None;
    }
    let formatted = fmt_date(Some(raw));
    if formatted.is_empty() || formatted == UNKNOWN_DATE {
        None
    } else {
        Some(formatted)
    }
}

fn digest_work_cmp(left: &MergedWork, right: &MergedWork) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (digest_work_date(left), digest_work_date(right)) {
        (Some(left_date), Some(right_date)) => right_date.cmp(&left_date),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

struct DigestGroup<'a> {
    source_type: &'a str,
    source_name: &'a str,
    works: Vec<&'a MergedWork>,
}

/// Build the daily digest index card as plain HTML (copyable `<code>` work
/// ids): title, subtitle, one numbered group per favorite actress or
/// subscribed series with one work line per work, and a hint above a
/// two-column magnet keyboard with the collection/menu row.
pub fn format_digest(
    items: &[DigestItem],
    date_label: &str,
    callback: &CallbackStore,
    t: TranslateFn<'_>,
) -> (String, InlineKeyboardMarkup) {
    let mut groups: Vec<DigestGroup<'_>> = Vec::new();
    for item in items {
        let source_type = item.source_type.as_str();
        let source_name = item.source_name.as_str();
        if let Some(group) = groups
            .iter_mut()
            .find(|group| group.source_type == source_type && group.source_name == source_name)
        {
            group.works.push(&item.work);
        } else {
            groups.push(DigestGroup {
                source_type,
                source_name,
                works: vec![&item.work],
            });
        }
    }
    for group in &mut groups {
        group
            .works
            .sort_by(|left, right| digest_work_cmp(left, right));
    }
    groups.sort_by_key(|group| usize::from(group.source_type != "favorite"));

    let favorite_groups = groups
        .iter()
        .filter(|group| group.source_type == "favorite")
        .count();
    let series_groups = groups
        .iter()
        .filter(|group| group.source_type == "series")
        .count();

    let mut meta: Vec<String> = Vec::new();
    let date_label = date_label.trim();
    if !date_label.is_empty() {
        meta.push(format!("📅 {date_label}"));
    }
    if favorite_groups > 0 {
        meta.push(t(
            "push_digest_actress_count",
            &[&favorite_groups.to_string()],
        ));
    }
    if series_groups > 0 {
        meta.push(t("push_digest_series_count", &[&series_groups.to_string()]));
    }
    let meta = join_meta(&meta);

    let mut blocks = vec![format!(
        "<b>{}</b>",
        t("push_digest_title", &[&items.len().to_string()])
    )];
    if !meta.is_empty() {
        blocks.push(format!("<i>{meta}</i>"));
    }

    let mut buttons: Vec<InlineKeyboardButton> = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        let label = if group.source_type == "series" {
            let name = truncate_chars(group.source_name.trim(), DIGEST_GROUP_SERIES_MAX);
            escape_html(&t("push_digest_series_group", &[&name]))
        } else {
            format!(
                "👩 {}",
                escape_html(&truncate_chars(
                    group.source_name.trim(),
                    DIGEST_GROUP_ACTRESS_MAX,
                ))
            )
        };
        let mut group_body = format!("<b>{:02}</b>  <b>{label}</b>", index + 1);

        for work in &group.works {
            let raw_id = work.id.trim();
            let id_label = if raw_id.is_empty() {
                t("push_unknown", &[])
            } else {
                truncate_chars(raw_id, DIGEST_ID_MAX)
            };
            let mut segments = vec![format!("🎬 <code>{}</code>", escape_html(&id_label))];
            if let Some(date) = digest_work_date(work) {
                segments.push(format!(
                    "📅 {}",
                    escape_html(&truncate_chars(&date, DIGEST_DATE_MAX))
                ));
            }
            let raw_title = work.title.trim();
            if !raw_title.is_empty() {
                segments.push(escape_html(&truncate_chars(raw_title, DIGEST_TITLE_MAX)));
            }
            group_body.push('\n');
            group_body.push_str(&segments.join("  "));

            let av_id = work.id.trim();
            buttons.push(InlineKeyboardButton::callback(
                t("search_magnet_for", &[av_id]),
                callback.act_callback_data("magnet", av_id),
            ));
        }
        blocks.push(group_body);
    }

    blocks.push(format!("<i>{}</i>", t("push_digest_hint", &[])));

    let mut keyboard_rows: Vec<Vec<InlineKeyboardButton>> =
        buttons.chunks(2).map(|chunk| chunk.to_vec()).collect();
    keyboard_rows.push(vec![
        InlineKeyboardButton::callback(t("menu_collection", &[]), "hub:collection".to_string()),
        InlineKeyboardButton::callback(t("nav_menu", &[]), encode_nav("menu", &[])),
    ]);

    (
        blocks.join("\n\n"),
        InlineKeyboardMarkup::new(keyboard_rows),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MagnetLink;

    fn tf(key: &str, args: &[&str]) -> String {
        let template = match key {
            "push_title" => "📬 NEW",
            "push_unknown" => "?",

            "push_digest_title" => "📬 DIGEST {}",
            "push_digest_actress_count" => "👩 {} actresses",
            "push_digest_series_count" => "📺 {} series",
            "push_digest_series_group" => "📺 SERIES {}",
            "push_digest_hint" => "💡 HINT",
            "menu_collection" => "COLLECTION",
            "nav_menu" => "MENU",
            "push_detail_btn" => "📄 DETAIL",
            "search_magnet_for" => "MAG {}",
            "push_query_btn" => "🔍 Q {}",
            "push_magnet_hdr" => "🧲 MAGNETS",
            "push_magnet_more" => "🧲 +{}",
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

    fn make_store() -> (tempfile::TempDir, CallbackStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = CallbackStore::new(604_800, dir.path().join("callbacks.json")).unwrap();
        (dir, store)
    }

    #[test]
    fn full_work_layout_and_buttons() {
        let (_dir, store) = make_store();
        let work = MergedWork {
            id: "TEST-001".to_string(),
            title: "Test Title".to_string(),
            date: "2026-07-01".to_string(),
            url: "https://example.com/work/TEST-001".to_string(),
            ..Default::default()
        };
        let (caption, kb) = format_push_notification("TestActress", &work, &store, &tf);
        assert_eq!(
            caption,
            "<b>📬 NEW</b>\n<b>🎬 TEST-001</b>\n<b>👩 TestActress</b>\n<blockquote>Test Title</blockquote>\n<i>📅 2026-07-01</i>"
        );
        let detail_row = &kb.inline_keyboard[0];
        assert_eq!(detail_row.len(), 2);
        assert!(
            detail_row[0]
                .callback_data
                .as_deref()
                .unwrap()
                .starts_with("act:favquery:")
        );
        assert_eq!(
            detail_row[1].url.as_deref(),
            Some("https://example.com/work/TEST-001")
        );
        let magnet_row = &kb.inline_keyboard[1];
        assert_eq!(magnet_row.len(), 1);
        assert!(
            magnet_row[0]
                .callback_data
                .as_deref()
                .unwrap()
                .starts_with("act:magnet:")
        );
        let token = magnet_row[0]
            .callback_data
            .as_deref()
            .unwrap()
            .strip_prefix("act:")
            .unwrap();
        assert_eq!(
            store.resolve_callback("magnet", token, false).as_deref(),
            Some("TEST-001")
        );
    }

    #[test]
    fn magnets_compact_and_escape() {
        let long_link = format!(
            "magnet:?xt=urn:btih:ABCDEF&{}",
            (0..20)
                .map(|i| format!("tr=udp://tracker{i}.example:80"))
                .collect::<Vec<_>>()
                .join("&")
        );
        let work = MergedWork {
            id: "TEST-004".to_string(),
            magnets: vec![MagnetLink {
                magnet: long_link,
                ..Default::default()
            }],
            ..Default::default()
        };
        let (_dir, store) = make_store();
        let (caption, kb) = format_push_notification("TestActress", &work, &store, &tf);
        assert!(caption.contains("<code>magnet:?xt=urn:btih:ABCDEF</code>"));
        assert!(!caption.contains("tracker1.example"));
        assert_eq!(kb.inline_keyboard[0].len(), 1);
        assert_eq!(kb.inline_keyboard[1].len(), 1);
    }

    #[test]
    fn escaping_unknown_and_url_validation() {
        let (_dir, store) = make_store();
        let work = MergedWork {
            id: "TEST-005".to_string(),
            title: "<script>alert(1)</script>".to_string(),
            date: "2026-01-01".to_string(),
            ..Default::default()
        };
        let (caption, kb) = format_push_notification("A&B", &work, &store, &tf);
        assert!(!caption.contains("<script>"));
        assert!(caption.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(caption.contains("A&amp;B"));
        assert_eq!(kb.inline_keyboard[0].len(), 1);
        assert_eq!(kb.inline_keyboard[1].len(), 1);

        let unknown = MergedWork {
            id: "".to_string(),
            date: "未知".to_string(),
            ..Default::default()
        };
        let (caption, kb) = format_push_notification("TestActress", &unknown, &store, &tf);
        assert!(caption.contains("<b>🎬 ?</b>"));
        assert!(!caption.contains("2026"));
        assert!(!caption.contains("<blockquote>"));
        assert_eq!(kb.inline_keyboard[0].len(), 1);
        assert_eq!(kb.inline_keyboard[1].len(), 1);

        for bad_url in ["javascript:alert(1)", "https://", "http:// ", ""] {
            let work = MergedWork {
                id: "X".to_string(),
                url: bad_url.to_string(),
                ..Default::default()
            };
            let (_, kb) = format_push_notification("TestActress", &work, &store, &tf);
            assert_eq!(kb.inline_keyboard[0].len(), 1, "{bad_url}");
            assert!(kb.inline_keyboard[0].iter().all(|b| b.url.is_none()));
        }
    }

    #[test]
    fn long_title_truncated_and_compact_magnet() {
        let (_dir, store) = make_store();
        let work = MergedWork {
            id: "TEST-006".to_string(),
            title: "X".repeat(500),
            ..Default::default()
        };
        let (caption, _) = format_push_notification("TestActress", &work, &store, &tf);
        assert!(caption.contains(&format!("<blockquote>{}</blockquote>", "X".repeat(200))));
        assert_eq!(
            compact_magnet("  magnet:?xt=urn:btih:XYZ  ", 280),
            "magnet:?xt=urn:btih:XYZ"
        );
        assert_eq!(
            compact_magnet("magnet:?xt=urn:btih:XYZ&tr=udp://a", 10),
            "magnet:?xt=urn:btih:XYZ"
        );
        assert_eq!(compact_magnet("short", 10), "short");
    }

    fn digest_item(
        source_type: &str,
        source_name: &str,
        id: &str,
        date: &str,
        title: &str,
    ) -> DigestItem {
        DigestItem {
            source_type: source_type.to_string(),
            source_name: source_name.to_string(),
            work: MergedWork {
                id: id.to_string(),
                date: date.to_string(),
                title: title.to_string(),
                ..Default::default()
            },
        }
    }

    fn work_button_labels(kb: &InlineKeyboardMarkup) -> Vec<String> {
        let rows = &kb.inline_keyboard;
        rows[..rows.len() - 1]
            .iter()
            .flatten()
            .map(|button| button.text.clone())
            .collect()
    }

    fn magnet_ids(store: &CallbackStore, kb: &InlineKeyboardMarkup) -> Vec<String> {
        let rows = &kb.inline_keyboard;
        rows[..rows.len() - 1]
            .iter()
            .flatten()
            .map(|button| {
                let data = button.callback_data.as_deref().unwrap();
                let token = data
                    .strip_prefix("act:")
                    .unwrap_or_else(|| panic!("unexpected callback data: {data}"));
                store
                    .resolve_callback("magnet", token, false)
                    .expect("magnet token resolves")
            })
            .collect()
    }

    #[test]
    fn digest_single_favorite_group() {
        let (_dir, store) = make_store();
        let items = vec![digest_item(
            "favorite",
            "Actress A",
            "SSIS-999",
            "2026-12-21",
            "Title A",
        )];
        let (text, kb) = format_digest(&items, "2026-12-22", &store, &tf);
        assert_eq!(
            text,
            "<b>📬 DIGEST 1</b>\n\n<i>📅 2026-12-22 · 👩 1 actresses</i>\n\n<b>01</b>  <b>👩 Actress A</b>\n🎬 <code>SSIS-999</code>  📅 2026-12-21  Title A\n\n<i>💡 HINT</i>"
        );
        assert!(!text.contains("<h3>") && !text.contains("<footer>") && !text.contains("<p>"));
        assert_eq!(kb.inline_keyboard.len(), 2);
        let work_row = &kb.inline_keyboard[0];
        assert_eq!(work_row.len(), 1);
        assert_eq!(work_row[0].text, "MAG SSIS-999");
        let data = work_row[0].callback_data.as_deref().unwrap();
        let token = data.strip_prefix("act:").unwrap();
        assert_eq!(
            store.resolve_callback("magnet", token, false).as_deref(),
            Some("SSIS-999")
        );
        let footer = &kb.inline_keyboard[1];
        assert_eq!(footer.len(), 2);
        assert_eq!(footer[0].text, "COLLECTION");
        assert_eq!(footer[0].callback_data.as_deref(), Some("hub:collection"));
        assert_eq!(footer[1].text, "MENU");
        assert_eq!(footer[1].callback_data.as_deref(), Some("nav:page:menu"));
        assert!(footer.iter().all(|button| button.url.is_none()));
    }

    #[test]
    fn digest_mixed_favorite_and_series_groups() {
        let (_dir, store) = make_store();
        let items = vec![
            digest_item("series", "Series X", "SER-002", "2026-12-20", "Series Work"),
            digest_item("favorite", "Actress A", "FAV-001", "2026-12-21", "Fav Work"),
            digest_item(
                "favorite",
                "Actress B",
                "FAV-002",
                "2026-12-19",
                "Second Fav",
            ),
            digest_item(
                "series",
                "Series X",
                "SER-001",
                "2026-12-18",
                "Older Series Work",
            ),
        ];
        let (text, kb) = format_digest(&items, "2026-12-22", &store, &tf);
        assert_eq!(
            text,
            "<b>📬 DIGEST 4</b>\n\n<i>📅 2026-12-22 · 👩 2 actresses · 📺 1 series</i>\n\n<b>01</b>  <b>👩 Actress A</b>\n🎬 <code>FAV-001</code>  📅 2026-12-21  Fav Work\n\n<b>02</b>  <b>👩 Actress B</b>\n🎬 <code>FAV-002</code>  📅 2026-12-19  Second Fav\n\n<b>03</b>  <b>📺 SERIES Series X</b>\n🎬 <code>SER-002</code>  📅 2026-12-20  Series Work\n🎬 <code>SER-001</code>  📅 2026-12-18  Older Series Work\n\n<i>💡 HINT</i>"
        );
        assert_eq!(
            work_button_labels(&kb),
            vec!["MAG FAV-001", "MAG FAV-002", "MAG SER-002", "MAG SER-001"]
        );
        assert_eq!(
            kb.inline_keyboard
                .iter()
                .map(|row| row.len())
                .collect::<Vec<_>>(),
            vec![2, 2, 2]
        );
        assert_eq!(
            magnet_ids(&store, &kb),
            vec!["FAV-001", "FAV-002", "SER-002", "SER-001"]
        );
        let footer = kb.inline_keyboard.last().unwrap();
        assert_eq!(footer[0].callback_data.as_deref(), Some("hub:collection"));
        assert_eq!(footer[1].callback_data.as_deref(), Some("nav:page:menu"));
    }

    #[test]
    fn digest_sorts_works_by_date_with_unknown_last_and_stable_ties() {
        let (_dir, store) = make_store();
        let items = vec![
            digest_item("favorite", "Actress A", "W1", "2026-12-20", "T1"),
            digest_item("favorite", "Actress A", "W2", "未知", "T2"),
            digest_item("favorite", "Actress A", "W3", "2026-12-22", "T3"),
            digest_item("favorite", "Actress A", "W4", "", "T4"),
            digest_item("favorite", "Actress A", "W5", "2026-12-20", "T5"),
            digest_item("favorite", "Actress A", "W6", "2026-12-21", "T6"),
        ];
        let (text, kb) = format_digest(&items, "2026-12-22", &store, &tf);
        let body = text.split("\n\n").nth(2).expect("group block");
        assert_eq!(
            body,
            "<b>01</b>  <b>👩 Actress A</b>\n🎬 <code>W3</code>  📅 2026-12-22  T3\n🎬 <code>W6</code>  📅 2026-12-21  T6\n🎬 <code>W1</code>  📅 2026-12-20  T1\n🎬 <code>W5</code>  📅 2026-12-20  T5\n🎬 <code>W2</code>  T2\n🎬 <code>W4</code>  T4"
        );
        assert!(!text.contains("未知"));
        assert_eq!(
            magnet_ids(&store, &kb),
            vec!["W3", "W6", "W1", "W5", "W2", "W4"]
        );
    }

    #[test]
    fn digest_escapes_external_html_and_never_emits_magnets() {
        let (_dir, store) = make_store();
        let mut favorite = digest_item(
            "favorite",
            "A&B <i>\"Q\"</i>",
            "ID<&>\"1",
            "2026-12-21",
            "T<&>\"2</b><b>x",
        );
        favorite.work.magnets.push(MagnetLink {
            magnet: "magnet:?xt=urn:btih:ABCDEF&tr=udp://tracker.example:80".to_string(),
            ..Default::default()
        });
        let items = vec![
            favorite,
            digest_item("series", "S<&>\"3", "SER<&>\"4", "2026-12-20", "ST<&>\"5"),
        ];
        let (text, kb) = format_digest(&items, "2026-12-22", &store, &tf);
        assert!(text.contains("<b>01</b>  <b>👩 A&amp;B &lt;i&gt;\"Q\"&lt;/i&gt;</b>\n"));
        assert!(text.contains("🎬 <code>ID&lt;&amp;&gt;\"1</code>"));
        assert!(text.contains("📅 2026-12-21  T&lt;&amp;&gt;\"2&lt;/b&gt;&lt;b&gt;x"));
        assert!(text.contains("<b>02</b>  <b>📺 SERIES S&lt;&amp;&gt;\"3</b>\n"));
        assert!(
            text.contains("🎬 <code>SER&lt;&amp;&gt;\"4</code>  📅 2026-12-20  ST&lt;&amp;&gt;\"5")
        );
        assert!(!text.contains("magnet:"));
        assert!(!text.contains("<i>\"Q\"</i>"));
        assert!(!text.contains("</b><b>x"));
        // Plain HTML card: no shelf tag, no rich block tags, one code span per work id.
        assert!(!text.contains("〔"));
        assert!(text.starts_with("<b>📬 DIGEST 2</b>"));
        assert!(text.ends_with("<i>💡 HINT</i>"));
        assert!(!text.contains("<h3>") && !text.contains("<footer>") && !text.contains("<p>"));
        assert_eq!(text.matches("<code>").count(), 2);
        assert_eq!(magnet_ids(&store, &kb), vec!["ID<&>\"1", "SER<&>\"4"]);
    }

    #[test]
    fn digest_truncates_long_group_names_titles_and_ids() {
        let (_dir, store) = make_store();
        let long_actress = "N".repeat(40);
        let long_series = "S".repeat(30);
        let long_id = "I".repeat(30);
        let long_title = "T".repeat(60);
        let long_series_id = "J".repeat(30);
        let items = vec![
            digest_item(
                "favorite",
                &long_actress,
                &long_id,
                "2026-12-21",
                &long_title,
            ),
            digest_item("series", &long_series, &long_series_id, "", ""),
        ];
        let (text, kb) = format_digest(&items, "2026-12-22", &store, &tf);
        let actress_label = format!("{}…", "N".repeat(29));
        let series_label = format!("📺 SERIES {}…", "S".repeat(23));
        let id_label = format!("{}…", "I".repeat(23));
        let title_label = format!("{}…", "T".repeat(47));
        let series_id_label = format!("{}…", "J".repeat(23));
        assert!(text.contains(&format!("<b>01</b>  <b>👩 {actress_label}</b>\n")));
        assert!(text.contains(&format!("<b>02</b>  <b>{series_label}</b>\n")));
        assert!(text.contains(&format!(
            "🎬 <code>{id_label}</code>  📅 2026-12-21  {title_label}"
        )));
        assert!(text.contains(&format!("\n🎬 <code>{series_id_label}</code>")));
        assert!(!text.contains(&long_actress));
        assert!(!text.contains(&long_series));
        assert!(!text.contains(&long_id));
        assert!(!text.contains(&long_title));
        assert!(text.chars().count() < 4096);
        assert_eq!(magnet_ids(&store, &kb), vec![long_id, long_series_id]);
    }

    #[test]
    fn digest_omits_missing_fields_and_uses_unknown_id() {
        let (_dir, store) = make_store();
        let items = vec![digest_item("favorite", "Actress A", "", "未知", "")];
        let (text, kb) = format_digest(&items, "", &store, &tf);
        assert_eq!(
            text,
            "<b>📬 DIGEST 1</b>\n\n<i>👩 1 actresses</i>\n\n<b>01</b>  <b>👩 Actress A</b>\n🎬 <code>?</code>\n\n<i>💡 HINT</i>"
        );
        assert_eq!(kb.inline_keyboard.len(), 2);
        let button = &kb.inline_keyboard[0][0];
        assert_eq!(button.text, "MAG ");
        let token = button
            .callback_data
            .as_deref()
            .unwrap()
            .strip_prefix("act:")
            .unwrap();
        assert_eq!(
            store.resolve_callback("magnet", token, false).as_deref(),
            Some("")
        );
    }

    #[test]
    fn digest_series_only_meta_omits_actress_count() {
        let (_dir, store) = make_store();
        let items = vec![digest_item(
            "series",
            "Series X",
            "SER-1",
            "2026-12-20",
            "Work",
        )];
        let (text, _kb) = format_digest(&items, "2026-12-22", &store, &tf);
        assert!(text.contains("<i>📅 2026-12-22 · 📺 1 series</i>"));
        assert!(!text.contains("actresses"));
    }

    #[test]
    fn digest_renders_zh_locale_card() {
        let (_dir, store) = make_store();
        let i18n = crate::services::i18n::I18nService::new(crate::services::i18n::LANG_ZH);
        let zh = |key: &str, args: &[&str]| i18n.tf(key, crate::services::i18n::LANG_ZH, args);
        let items = vec![
            digest_item("favorite", "三上悠亜", "SSIS-001", "2026-12-21", "作品一"),
            digest_item("series", "系列A", "SER-001", "2026-12-20", "作品二"),
        ];
        let (text, kb) = format_digest(&items, "2026-12-22", &store, &zh);
        assert_eq!(
            text,
            "<b>📬 今日新作 · 2 部</b>\n\n<i>📅 2026-12-22 · 👩 1 位女优 · 📺 1 个系列</i>\n\n<b>01</b>  <b>👩 三上悠亜</b>\n🎬 <code>SSIS-001</code>  📅 2026-12-21  作品一\n\n<b>02</b>  <b>📺 系列 · 系列A</b>\n🎬 <code>SER-001</code>  📅 2026-12-20  作品二\n\n<i>💡 点按下方「磁力 番号」查看链接。</i>"
        );
        assert_eq!(
            work_button_labels(&kb),
            vec!["🧲 磁力 SSIS-001", "🧲 磁力 SER-001"]
        );
        let footer = kb.inline_keyboard.last().unwrap();
        assert_eq!(footer[0].text, "⭐ 收藏");
        assert_eq!(footer[0].callback_data.as_deref(), Some("hub:collection"));
        assert_eq!(footer[1].text, "主菜单");
        assert_eq!(footer[1].callback_data.as_deref(), Some("nav:page:menu"));
    }

    #[test]
    fn digest_empty_items_keeps_footer_and_hint() {
        let (_dir, store) = make_store();
        let (text, kb) = format_digest(&[], "2026-12-22", &store, &tf);
        assert_eq!(
            text,
            "<b>📬 DIGEST 0</b>\n\n<i>📅 2026-12-22</i>\n\n<i>💡 HINT</i>"
        );
        assert_eq!(kb.inline_keyboard.len(), 1);
        assert_eq!(kb.inline_keyboard[0].len(), 2);
    }

    #[test]
    fn digest_escapes_meta_date_label_and_stays_under_limit() {
        let (_dir, store) = make_store();
        let items = vec![digest_item(
            "favorite",
            "Actress A",
            "W1",
            "2026-12-21",
            "T1",
        )];
        let (text, _kb) = format_digest(&items, "<b>2026-12-22</b>", &store, &tf);
        assert!(
            text.contains("<i>📅 <b>2026-12-22</b> · 👩 1 actresses</i>"),
            "{text}"
        );
        assert!(text.chars().count() < 4096);
    }
}
