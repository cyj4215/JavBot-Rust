use crate::formatters::ui::TranslateFn;
use crate::models::MagnetLink;
use crate::telegram::types::InlineKeyboardMarkup;
use crate::util::html::escape_html;
use std::collections::BTreeSet;

const MAX_ITEMS: usize = 5;
const TITLE_CAP: usize = 60;

fn has_flag(item: &MagnetLink, flag: &str) -> bool {
    item.tags.iter().any(|tag| tag == flag)
}

pub fn format_magnet_summary(
    query: &str,
    items: &[MagnetLink],
    detail_lines: &[String],
    filter_label: &str,
    empty_key: &str,
    t: TranslateFn<'_>,
) -> (String, Option<InlineKeyboardMarkup>) {
    // Plain HTML card (copyable `<code>` magnets): title, query, filter hint,
    // detail lines, numbered items, then the source line separated by blank lines.
    let mut blocks = vec![
        format!("<b>{}</b>", t("magnet_result", &[])),
        format!("🔍 <b>{}</b>", escape_html(query)),
    ];
    if !filter_label.is_empty() {
        blocks.push(format!(
            "<i>{}</i>",
            t(
                "magnet_filter_hint",
                &[&escape_html(filter_label), &items.len().to_string()],
            )
        ));
    }
    if !detail_lines.is_empty() {
        blocks.push(detail_lines.join("\n"));
    }
    if items.is_empty() {
        // Plain HTML keeps the multi-line empty copy as-is (real newlines).
        blocks.push(t(empty_key, &[]));
        return (blocks.join("\n\n"), None);
    }
    for (offset, item) in items.iter().take(MAX_ITEMS).enumerate() {
        let idx = offset + 1;
        let title = item.title.trim();
        let title_part: String = title.chars().take(TITLE_CAP).collect();
        let shown_title: String = if title_part.is_empty() {
            query.to_string()
        } else {
            title_part
        };
        let mut entry = format!("🎯 <b>{idx:02}</b>  <b>{}</b>", escape_html(&shown_title));
        let mut meta: Vec<String> = Vec::new();
        if !item.size.trim().is_empty() {
            meta.push(format!("📦 {}", escape_html(&item.size)));
        }
        if has_flag(item, "中字") {
            meta.push(format!("💬 {}", t("magnet_tag_subs", &[])));
        }
        if item.seeders > 0 {
            meta.push(format!(
                "🌱 {}",
                t("magnet_item_seeders", &[&item.seeders.to_string()])
            ));
        }
        if !meta.is_empty() {
            entry.push('\n');
            entry.push_str(&meta.join(" · "));
        }
        if !item.magnet.is_empty() && item.magnet.starts_with("magnet:") {
            entry.push('\n');
            entry.push_str(&format!("<code>{}</code>", escape_html(&item.magnet)));
        }
        blocks.push(entry);
    }

    let sources: BTreeSet<&str> = items
        .iter()
        .take(MAX_ITEMS)
        .map(|item| item.source.as_str())
        .filter(|source| !source.is_empty())
        .collect();
    if !sources.is_empty() {
        let joined = sources.into_iter().collect::<Vec<_>>().join(" + ");
        blocks.push(format!("<i>{}</i>", t("magnet_source_line", &[&joined])));
    }

    (blocks.join("\n\n"), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(key: &str, args: &[&str]) -> String {
        let template = match key {
            "magnet_result" => "🧲 磁力搜索",
            "magnet_filter_hint" => "🎯 过滤 {} 共 {} 条",
            "magnet_tag_subs" => "中字",
            "magnet_item_seeders" => "做种 {}",
            "magnet_source_line" => "📡 来源：{}",
            "magnet_no_result" => "❌ 未找到\n💡 相关",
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

    fn item(title: &str, source: &str, seeders: i64, tags: &[&str]) -> MagnetLink {
        MagnetLink {
            title: title.to_string(),
            magnet: "magnet:?xt=urn:btih:ABC".to_string(),
            size: "1.2GB".to_string(),
            source: source.to_string(),
            tags: tags.iter().map(|s| s.to_string()).collect(),
            seeders,
        }
    }

    #[test]
    fn renders_fixed_fields_and_sources() {
        let items = vec![
            item("Title A", "sukebei", 12, &["中字"]),
            item("Title B", "javbus", 0, &[]),
            item("Title C", "sukebei", 3, &[]),
        ];
        let detail = vec!["<b>详情</b>".to_string()];
        let (text, markup) =
            format_magnet_summary("ABC-123", &items, &detail, "中字", "magnet_no_result", &t);
        assert!(markup.is_none());
        assert!(text.starts_with(
            "<b>🧲 磁力搜索</b>\n\n🔍 <b>ABC-123</b>\n\n<i>🎯 过滤 中字 共 3 条</i>\n\n<b>详情</b>\n\n"
        ));
        assert!(text.contains(
            "🎯 <b>01</b>  <b>Title A</b>\n📦 1.2GB · 💬 中字 · 🌱 做种 12\n<code>magnet:?xt=urn:btih:ABC</code>"
        ));
        assert!(text.contains(
            "🎯 <b>02</b>  <b>Title B</b>\n📦 1.2GB\n<code>magnet:?xt=urn:btih:ABC</code>"
        ));
        assert!(text.ends_with("<i>📡 来源：javbus + sukebei</i>"));
        assert!(!text.contains("<h3>") && !text.contains("<footer>") && !text.contains("<p>"));
    }

    #[test]
    fn caps_items_and_title_and_handles_empty() {
        let items: Vec<MagnetLink> = (0..6)
            .map(|i| item(&format!("{} {}", "x".repeat(70), i), "src", 0, &[]))
            .collect();
        let (text, _) = format_magnet_summary("", &items, &[], "", "magnet_no_result", &t);
        assert!(!text.contains("<b>06</b>"));
        assert!(!text.contains(&"x".repeat(61)));
        assert!(text.contains(&format!("<b>{}</b>", "x".repeat(60))));
        let (empty_text, _) = format_magnet_summary("q", &[], &[], "", "magnet_no_result", &t);
        assert!(
            empty_text.ends_with("❌ 未找到\n💡 相关"),
            "text={empty_text}"
        );
        // Plain HTML keeps the multi-line empty copy as real newlines.
        assert!(
            empty_text.contains("🔍 <b>q</b>\n\n❌ 未找到\n💡 相关"),
            "text={empty_text}"
        );
        assert!(!empty_text.contains("<p>") && !empty_text.contains("<br>"));
        let title_less = vec![MagnetLink {
            title: String::new(),
            ..Default::default()
        }];
        let (text, _) = format_magnet_summary(
            "fallback-query",
            &title_less,
            &[],
            "",
            "magnet_no_result",
            &t,
        );
        assert!(text.contains("🔍 <b>fallback-query</b>"));
    }

    #[test]
    fn omits_missing_meta_and_magnet_segments() {
        let query_only = vec![MagnetLink {
            title: "Only Title".to_string(),
            ..Default::default()
        }];
        let (text, _) = format_magnet_summary("Q", &query_only, &[], "", "magnet_no_result", &t);
        assert!(text.contains("🎯 <b>01</b>  <b>Only Title</b>"));
        assert!(!text.contains("<i>📡"));
        assert!(!text.contains("<p>") && !text.contains("<br>"));

        let magnet_only = vec![MagnetLink {
            title: "Mag".to_string(),
            magnet: "magnet:?xt=urn:btih:M".to_string(),
            ..Default::default()
        }];
        let (text, _) = format_magnet_summary("Q", &magnet_only, &[], "", "magnet_no_result", &t);
        assert!(text.contains("🎯 <b>01</b>  <b>Mag</b>\n<code>magnet:?xt=urn:btih:M</code>"));
        assert!(!text.contains("<br>"));

        let meta_only = vec![MagnetLink {
            title: "Meta".to_string(),
            size: "900MB".to_string(),
            ..Default::default()
        }];
        let (text, _) = format_magnet_summary("Q", &meta_only, &[], "", "magnet_no_result", &t);
        assert!(text.contains("🎯 <b>01</b>  <b>Meta</b>\n📦 900MB"));
        assert!(!text.contains("<br>"));
    }
}
