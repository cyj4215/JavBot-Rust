use crate::callback::CallbackStore;
use crate::formatters::ui::TranslateFn;
use crate::models::MergedWork;
use crate::telegram::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use crate::util::html::escape_html;
use once_cell::sync::Lazy;
use regex::Regex;
use url::Url;

const TITLE_MAX: usize = 200;
const UNKNOWN_DATE: &str = "未知";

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

    let mut lines = vec![
        t("push_title", &[]),
        format!("<b>🎬 <code>{}</code></b>", escape_html(&av_id)),
    ];
    if !title_raw.is_empty() {
        lines.push(format!(
            "<blockquote>{}</blockquote>",
            escape_html(&title_raw)
        ));
    }

    let mut tags = vec![escape_html(&t("push_actress_tag", &[actress_name]))];
    if !date.is_empty() && date != UNKNOWN_DATE {
        tags.push(escape_html(&t("push_date_tag", &[date])));
    }
    lines.push(
        tags.iter()
            .map(|tag| format!("<code>{tag}</code>"))
            .collect::<Vec<_>>()
            .join("　"),
    );

    let magnets: Vec<&crate::models::MagnetLink> = work
        .magnets
        .iter()
        .filter(|item| item.magnet.starts_with("magnet:"))
        .collect();
    if !magnets.is_empty() {
        lines.push(String::new());
        lines.push(t("push_magnet_hdr", &[]));
        lines.push(format!(
            "<code>{}</code>",
            escape_html(&compact_magnet(&magnets[0].magnet, 280))
        ));
        if magnets.len() > 1 {
            lines.push(t("push_magnet_more", &[&(magnets.len() - 1).to_string()]));
        }
    }

    let mut row = vec![
        InlineKeyboardButton::callback(
            t("search_magnet_for", &[&av_id]),
            callback.act_callback_data("magnet", &av_id),
        ),
        InlineKeyboardButton::callback(
            t("push_query_btn", &[actress_name]),
            callback.act_callback_data("favquery", actress_name),
        ),
    ];
    if !work.url.is_empty() && work.url.chars().count() <= 256 && is_valid_url(&work.url) {
        row.push(InlineKeyboardButton::url(
            t("push_detail_btn", &[]),
            work.url.clone(),
        ));
    }

    (lines.join("\n"), InlineKeyboardMarkup::new(vec![row]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MagnetLink;

    fn tf(key: &str, args: &[&str]) -> String {
        let template = match key {
            "push_title" => "NEW",
            "push_unknown" => "?",
            "push_actress_tag" => "👩 {}",
            "push_date_tag" => "📅 {}",
            "push_detail_btn" => "DETAIL",
            "search_magnet_for" => "MAG {}",
            "push_query_btn" => "Q {}",
            "push_magnet_hdr" => "MAGNETS",
            "push_magnet_more" => "+{}",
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
            "NEW\n<b>🎬 <code>TEST-001</code></b>\n<blockquote>Test Title</blockquote>\n<code>👩 TestActress</code>　<code>📅 2026-07-01</code>"
        );
        let row = &kb.inline_keyboard[0];
        assert_eq!(row.len(), 3);
        assert!(
            row[0]
                .callback_data
                .as_deref()
                .unwrap()
                .starts_with("act:magnet:")
        );
        assert!(
            row[1]
                .callback_data
                .as_deref()
                .unwrap()
                .starts_with("act:favquery:")
        );
        let token = row[0]
            .callback_data
            .as_deref()
            .unwrap()
            .strip_prefix("act:")
            .unwrap();
        assert_eq!(
            store.resolve_callback("magnet", token, false).as_deref(),
            Some("TEST-001")
        );
        assert_eq!(
            row[2].url.as_deref(),
            Some("https://example.com/work/TEST-001")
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
        assert_eq!(kb.inline_keyboard[0].len(), 2);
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
        assert_eq!(kb.inline_keyboard[0].len(), 2);

        let unknown = MergedWork {
            id: "".to_string(),
            date: "未知".to_string(),
            ..Default::default()
        };
        let (caption, kb) = format_push_notification("TestActress", &unknown, &store, &tf);
        assert!(caption.contains("<code>?</code>"));
        assert!(!caption.contains("📅"));
        assert!(!caption.contains("<blockquote>"));
        assert_eq!(kb.inline_keyboard[0].len(), 2);

        for bad_url in ["javascript:alert(1)", "https://", "http:// ", ""] {
            let work = MergedWork {
                id: "X".to_string(),
                url: bad_url.to_string(),
                ..Default::default()
            };
            let (_, kb) = format_push_notification("TestActress", &work, &store, &tf);
            assert_eq!(kb.inline_keyboard[0].len(), 2, "{bad_url}");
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
}
