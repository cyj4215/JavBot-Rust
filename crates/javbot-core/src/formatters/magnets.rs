use crate::formatters::ui::{
    TranslateFn, join_blocks, nl2br_paras, rich_footer, rich_para, rich_quote, rich_title,
};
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
    let mut blocks = vec![
        rich_title(&t("magnet_result", &[])),
        rich_para(&format!("<b>{}</b>", escape_html(query))),
    ];
    if !filter_label.is_empty() {
        blocks.push(rich_para(&format!(
            "<i>{}</i>",
            t(
                "magnet_filter_hint",
                &[&escape_html(filter_label), &items.len().to_string()],
            )
        )));
    }
    if !detail_lines.is_empty() {
        blocks.push(rich_quote(&detail_lines.join("<br>")));
    }
    if items.is_empty() {
        // `magnet_no_result` is multi-line; plain newlines collapse inside rich
        // HTML, so render each line through `nl2br_paras` as block markup.
        blocks.push(nl2br_paras(&t(empty_key, &[])));
        return (join_blocks(&blocks), None);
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
        blocks.push(rich_para(&format!(
            "<code>{idx:02}</code>  <b>{}</b>",
            escape_html(&shown_title)
        )));
        let mut meta: Vec<String> = Vec::new();
        if !item.size.trim().is_empty() {
            meta.push(escape_html(&item.size));
        }
        if has_flag(item, "中字") {
            meta.push(t("magnet_tag_subs", &[]));
        }
        if item.seeders > 0 {
            meta.push(t("magnet_item_seeders", &[&item.seeders.to_string()]));
        }
        let magnet_line = (!item.magnet.is_empty() && item.magnet.starts_with("magnet:"))
            .then(|| format!("<code>{}</code>", escape_html(&item.magnet)));
        let meta_line = (!meta.is_empty()).then(|| meta.join(" · "));
        if let Some(line) = match (meta_line, magnet_line) {
            (Some(meta), Some(magnet)) => Some(format!("{meta}<br>{magnet}")),
            (Some(meta), None) => Some(meta),
            (None, Some(magnet)) => Some(magnet),
            (None, None) => None,
        } {
            blocks.push(rich_para(&line));
        }
    }

    let sources: BTreeSet<&str> = items
        .iter()
        .take(MAX_ITEMS)
        .map(|item| item.source.as_str())
        .filter(|source| !source.is_empty())
        .collect();
    if !sources.is_empty() {
        let joined = sources.into_iter().collect::<Vec<_>>().join(" + ");
        blocks.push(rich_footer(&t("magnet_source_line", &[&joined])));
    }

    (join_blocks(&blocks), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(key: &str, args: &[&str]) -> String {
        let template = match key {
            "magnet_result" => "磁力搜索",
            "magnet_filter_hint" => "过滤 {} 共 {} 条",
            "magnet_tag_subs" => "中字",
            "magnet_item_seeders" => "做种 {}",
            "magnet_source_line" => "来源：{}",
            "magnet_no_result" => "未找到\n相关",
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
            "<h3>磁力搜索</h3>\n\n<p><b>ABC-123</b></p>\n\n<p><i>过滤 中字 共 3 条</i></p>\n\n<blockquote><b>详情</b></blockquote>\n\n"
        ));
        assert!(text.contains(
            "<p><code>01</code>  <b>Title A</b></p>\n\n<p>1.2GB · 中字 · 做种 12<br><code>magnet:?xt=urn:btih:ABC</code></p>"
        ));
        assert!(text.contains(
            "<p><code>02</code>  <b>Title B</b></p>\n\n<p>1.2GB<br><code>magnet:?xt=urn:btih:ABC</code></p>"
        ));
        assert!(text.ends_with("<footer>来源：javbus + sukebei</footer>"));
    }

    #[test]
    fn caps_items_and_title_and_handles_empty() {
        let items: Vec<MagnetLink> = (0..6)
            .map(|i| item(&format!("{} {}", "x".repeat(70), i), "src", 0, &[]))
            .collect();
        let (text, _) = format_magnet_summary("", &items, &[], "", "magnet_no_result", &t);
        assert!(!text.contains("<code>06</code>"));
        assert!(!text.contains(&"x".repeat(61)));
        assert!(text.contains(&format!("<b>{}</b></p>", "x".repeat(60))));
        let (empty_text, _) = format_magnet_summary("q", &[], &[], "", "magnet_no_result", &t);
        assert!(
            empty_text.ends_with("<p>未找到<br>相关</p>"),
            "text={empty_text}"
        );
        // Regression: multi-line empty copy must never leave bare newlines or
        // nested <p> blocks inside a paragraph; blocks only meet at `\n\n`.
        assert!(
            empty_text.contains("</p>\n\n<p>未找到<br>相关</p>"),
            "text={empty_text}"
        );
        for block in empty_text.split("\n\n") {
            assert!(!block.contains('\n'), "bare newline in block: {block}");
            assert!(!block.contains("<p><p>"), "nested paragraph: {block}");
            assert!(!block.contains("</p></p>"), "nested paragraph: {block}");
        }
        assert_eq!(empty_text.matches("<p>").count(), 2, "text={empty_text}");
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
        assert!(text.contains("<b>fallback-query</b></p>"));
    }

    #[test]
    fn omits_missing_meta_and_magnet_segments() {
        let query_only = vec![MagnetLink {
            title: "Only Title".to_string(),
            ..Default::default()
        }];
        let (text, _) = format_magnet_summary("Q", &query_only, &[], "", "magnet_no_result", &t);
        assert!(text.contains("<p><code>01</code>  <b>Only Title</b></p>"));
        assert!(!text.contains("<footer>"));
        assert_eq!(text.matches("<p>").count(), 2, "text={text}");
        assert!(!text.contains("<br>"));

        let magnet_only = vec![MagnetLink {
            title: "Mag".to_string(),
            magnet: "magnet:?xt=urn:btih:M".to_string(),
            ..Default::default()
        }];
        let (text, _) = format_magnet_summary("Q", &magnet_only, &[], "", "magnet_no_result", &t);
        assert!(text.contains("<p><code>magnet:?xt=urn:btih:M</code></p>"));
        assert!(!text.contains("<br>"));

        let meta_only = vec![MagnetLink {
            title: "Meta".to_string(),
            size: "900MB".to_string(),
            ..Default::default()
        }];
        let (text, _) = format_magnet_summary("Q", &meta_only, &[], "", "magnet_no_result", &t);
        assert!(text.contains("<p>900MB</p>"));
        assert!(!text.contains("<br>"));
    }
}
