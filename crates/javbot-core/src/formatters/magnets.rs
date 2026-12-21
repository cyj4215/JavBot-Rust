use crate::formatters::ui::{TranslateFn, page_header};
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
    let subtitle = format!("🔍 <code>{}</code>", escape_html(query));
    let mut lines = vec![page_header(&t("magnet_result", &[]), Some(&subtitle))];
    if !filter_label.is_empty() {
        lines.push(t(
            "magnet_filter_hint",
            &[filter_label, &items.len().to_string()],
        ));
    }
    lines.push(String::new());
    lines.extend(detail_lines.iter().cloned());
    if items.is_empty() {
        lines.push(t(empty_key, &[]));
        return (lines.join("\n"), None);
    }

    for (offset, item) in items.iter().take(MAX_ITEMS).enumerate() {
        let idx = offset + 1;
        let title = item.title.trim();
        lines.push(format!("<b>🎯 {idx}\u{fe0f}\u{20e3}</b>"));
        let title_part: String = title.chars().take(TITLE_CAP).collect();
        let shown_title: String = if title_part.is_empty() {
            query.to_string()
        } else {
            title_part
        };
        lines.push(t("magnet_item_title", &[&escape_html(&shown_title)]));
        let zm = if has_flag(item, "中字") {
            t("magnet_yes", &[])
        } else {
            t("magnet_no", &[])
        };
        lines.push(t("magnet_item_zm", &[&zm]));
        lines.push(t("magnet_item_size", &[&escape_html(&item.size)]));
        if item.seeders > 0 {
            lines.push(t("magnet_item_seeders", &[&item.seeders.to_string()]));
        }
        if !item.magnet.is_empty() && item.magnet.starts_with("magnet:") {
            lines.push(format!("<code>{}</code>", escape_html(&item.magnet)));
        }
        lines.push(String::new());
    }

    let sources: BTreeSet<&str> = items
        .iter()
        .take(MAX_ITEMS)
        .map(|item| item.source.as_str())
        .filter(|source| !source.is_empty())
        .collect();
    if !sources.is_empty() {
        let joined = sources.into_iter().collect::<Vec<_>>().join(" + ");
        lines.push(t("magnet_source_line", &[&joined]));
    }

    (lines.join("\n"), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(key: &str, args: &[&str]) -> String {
        let template = match key {
            "magnet_result" => "磁力结果",
            "magnet_filter_hint" => "过滤 {} 共 {} 条",
            "magnet_item_title" => "标题：{}",
            "magnet_yes" => "有",
            "magnet_no" => "无",
            "magnet_item_zm" => "中字：{}",
            "magnet_item_size" => "大小：{}",
            "magnet_item_seeders" => "做种：{}",
            "magnet_source_line" => "来源：{}",
            "magnet_no_result" => "无结果",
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
        assert!(
            text.starts_with("<b>磁力结果</b>\n<i>🔍 <code>ABC-123</code></i>\n━━━━━━━━━━━━━━━━")
        );
        assert!(text.contains("过滤 中字 共 3 条\n\n<b>详情</b>"));
        assert!(text.contains("<b>🎯 1️⃣</b>\n标题：Title A\n中字：有\n大小：1.2GB\n做种：12\n<code>magnet:?xt=urn:btih:ABC</code>"));
        assert!(text.contains("<b>🎯 2️⃣</b>\n标题：Title B\n中字：无\n大小：1.2GB\n<code>magnet:?xt=urn:btih:ABC</code>"));
        assert!(text.ends_with("来源：javbus + sukebei"));
    }

    #[test]
    fn caps_items_and_title_and_handles_empty() {
        let items: Vec<MagnetLink> = (0..6)
            .map(|i| item(&format!("{} {}", "x".repeat(70), i), "src", 0, &[]))
            .collect();
        let (text, _) = format_magnet_summary("", &items, &[], "", "magnet_no_result", &t);
        assert!(!text.contains("🎯 6"));
        assert!(!text.contains(&"x".repeat(61)));
        assert!(text.contains(&format!("标题：{}", "x".repeat(60))));
        let (empty_text, _) = format_magnet_summary("q", &[], &[], "", "magnet_no_result", &t);
        assert!(empty_text.ends_with("\n\n无结果"));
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
        assert!(text.contains("标题：fallback-query"));
    }
}
