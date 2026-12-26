pub type TranslateFn<'a> = &'a (dyn Fn(&str, &[&str]) -> String + Send + Sync);

/// The single visual signature of the bot: a compact shelf label.
pub fn shelf_tag(label: &str) -> String {
    format!("<code>〔 {label} 〕</code>")
}

/// Card header: shelf tag, title, optional italic note.
pub fn card_header(tag: &str, title: &str, subtitle: Option<&str>) -> String {
    let mut lines = vec![shelf_tag(tag), format!("<b>{title}</b>")];
    if let Some(subtitle) = subtitle.filter(|value| !value.is_empty()) {
        lines.push(format!("<i>{subtitle}</i>"));
    }
    lines.join("\n")
}

pub fn section(title: &str, lines: &[String]) -> String {
    let mut out = vec![format!("<b>{title}</b>")];
    out.extend(lines.iter().filter(|line| !line.is_empty()).cloned());
    out.join("\n")
}

pub fn join_blocks(blocks: &[String]) -> String {
    blocks
        .iter()
        .map(|block| block.trim())
        .filter(|block| !block.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Truncate at a character boundary; reserves one character for the ellipsis.
pub fn truncate_chars(text: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= limit {
        return text.to_string();
    }
    let mut out: String = text.chars().take(limit - 1).collect();
    out.push('…');
    out
}

/// Join non-empty metadata fragments with the system's quiet middle dot.
pub fn join_meta(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|part| !part.trim().is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Rich-message card title. Callers escape user data before passing it in.
pub fn rich_title(text: &str) -> String {
    format!("<h3>{text}</h3>")
}

pub fn rich_heading(text: &str) -> String {
    format!("<h4>{text}</h4>")
}

pub fn rich_para(text: &str) -> String {
    format!("<p>{text}</p>")
}

pub fn rich_footer(text: &str) -> String {
    format!("<footer>{text}</footer>")
}

pub fn rich_quote(text: &str) -> String {
    format!("<blockquote>{text}</blockquote>")
}

pub fn rich_details(summary: &str, body: &str, open: bool) -> String {
    let open_attr = if open { " open" } else { "" };
    format!("<details{open_attr}><summary>{summary}</summary>{body}</details>")
}

/// Two-column table (`<table bordered striped>`), one row per pair, no header.
pub fn rich_table(rows: &[(String, String)]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let mut out = String::from("<table bordered striped>");
    for (left, right) in rows {
        out.push_str("<tr><td>");
        out.push_str(left);
        out.push_str("</td><td>");
        out.push_str(right);
        out.push_str("</td></tr>");
    }
    out.push_str("</table>");
    out
}

/// Convert plain-text newline line breaks into rich block/line markup:
/// blank-line runs become `<p>` blocks, single newlines become `<br>`, and
/// each non-empty line is trimmed. Inner HTML of each line is preserved.
pub fn nl2br_paras(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            if !out.ends_with("</p>") && !out.is_empty() {
                out.push_str("</p>");
            }
            continue;
        }
        if out.is_empty() || out.ends_with("</p>") {
            out.push_str("<p>");
        } else {
            out.push_str("<br>");
        }
        out.push_str(line);
    }
    if out.is_empty() {
        return out;
    }
    if !out.ends_with("</p>") {
        out.push_str("</p>");
    }
    out
}

/// Photo caption title (basic HTML only).
pub fn caption_title(text: &str) -> String {
    format!("<b>{text}</b>")
}

/// Parse one tag at the start of `s` (starting with `<`) and return its
/// lowercase name, whether it is a closing tag, and its length.
fn parse_tag(s: &str) -> Option<(String, bool, usize)> {
    if !s.starts_with('<') {
        return None;
    }
    let end = s.find('>')?;
    let inner = &s[1..end];
    if inner.is_empty() || inner.starts_with('!') || inner.starts_with('?') {
        return None;
    }
    let (is_closing, rest) = match inner.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }
    Some((name, is_closing, end + 1))
}

/// True when a table row still has a `<td>`/`<th>` cell after the current one.
fn has_cell_tag(row: &str) -> bool {
    let mut rest = row;
    while let Some(pos) = rest.find("<t") {
        let tail = &rest[pos + 2..];
        if (tail.starts_with('d') || tail.starts_with('h'))
            && matches!(
                tail.as_bytes().get(1).copied(),
                None | Some(b' ' | b'>' | b'\t' | b'\n')
            )
        {
            return true;
        }
        rest = &rest[pos + 1..];
    }
    false
}

/// Index of the matching `</name>` when `depth` is already 1 (the opening tag
/// was just consumed). Returns the byte offset where the closing tag starts.
fn find_matching_close(html: &str, name: &str, from: usize) -> Option<usize> {
    let open_lit = format!("<{name}");
    let close_lit = format!("</{name}");
    let mut depth = 1usize;
    let mut i = from;
    while i < html.len() {
        let pos = i + html[i..].find('<')?;
        let lower = html[pos..].to_ascii_lowercase();
        if lower.starts_with(&close_lit) {
            depth -= 1;
            if depth == 0 {
                return Some(pos);
            }
            i = pos + close_lit.len();
        } else if lower.starts_with(&open_lit)
            && matches!(
                lower.as_bytes().get(open_lit.len()).copied(),
                None | Some(b' ' | b'>' | b'\t' | b'\n' | b'/')
            )
        {
            depth += 1;
            i = pos + open_lit.len();
        } else {
            i = pos + 1;
        }
    }
    None
}

struct HtmlConverter {
    out: String,
    skip_until: Option<&'static str>,
}

impl HtmlConverter {
    fn convert(&mut self, html: &str) {
        let mut i = 0usize;
        while i < html.len() {
            let rest = &html[i..];
            let Some((name, is_closing, len)) = parse_tag(rest) else {
                let ch = rest.chars().next().unwrap();
                self.out.push(ch);
                i += ch.len_utf8();
                continue;
            };
            let tag_text = &rest[..len];
            let after = i + len;
            if let Some(skip) = self.skip_until {
                if is_closing && name == skip {
                    self.skip_until = None;
                }
                i = after;
                continue;
            }
            match name.as_str() {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    if is_closing {
                        self.out.push_str("</b>\n\n");
                    } else {
                        self.out.push_str("\n<b>");
                    }
                }
                "p" => self.out.push_str("\n\n"),
                "br" => self.out.push('\n'),
                "hr" => {}
                "footer" => {
                    if is_closing {
                        self.out.push_str("</i>\n\n");
                    } else {
                        self.out.push_str("\n<i>");
                    }
                }
                "details" if !is_closing => {
                    if let Some(close_start) = find_matching_close(html, "details", after) {
                        let close_len = html[close_start..].find('>').map(|p| p + 1).unwrap_or(0);
                        let inner = &html[after..close_start];
                        let rendered = render_details_inner(inner);
                        self.out.push_str(&rendered);
                        self.out.push('\n');
                        i = close_start + close_len;
                        continue;
                    }
                }
                "summary" => {
                    self.skip_until = Some("summary");
                }
                "table" | "ul" | "ol" => {
                    if is_closing {
                        self.out.push_str("\n\n");
                    } else {
                        self.out.push('\n');
                    }
                }
                "tr" => {
                    if is_closing {
                        self.out.push('\n');
                    }
                }
                "td" | "th" => {
                    if is_closing {
                        let lower = html[after..].to_ascii_lowercase();
                        let row_end = lower.find("</tr").unwrap_or(lower.len());
                        if has_cell_tag(&lower[..row_end]) {
                            self.out.push_str(" · ");
                        }
                    }
                }
                "li" => {
                    if !is_closing {
                        self.out.push_str("\n• ");
                    }
                }
                "b" | "strong" | "i" | "em" | "u" | "s" | "delete" | "strike" | "code" | "pre"
                | "a" | "blockquote" | "tg-spoiler" | "mark" | "tg-emoji" => {
                    if matches!(name.as_str(), "blockquote" | "pre") {
                        self.out.push_str("\n\n");
                    }
                    let normalized = match name.as_str() {
                        "strong" => "b",
                        "em" => "i",
                        "delete" | "strike" => "s",
                        others => others,
                    };
                    let name_end = tag_text
                        .char_indices()
                        .find(|(idx, c)| {
                            *idx >= (if is_closing { 2 } else { 1 })
                                && !(c.is_ascii_alphanumeric() || *c == '-')
                        })
                        .map(|(idx, _)| idx)
                        .unwrap_or(tag_text.len() - 1);
                    self.out.push('<');
                    if is_closing {
                        self.out.push('/');
                    }
                    self.out.push_str(normalized);
                    self.out.push_str(&tag_text[name_end..]);
                }
                _ => {}
            }
            i = after;
        }
    }
}

fn render_details_inner(inner: &str) -> String {
    let lower = inner.to_ascii_lowercase();
    if let Some(sum_pos) = lower.find("<summary")
        && let Some(sum_open_rel) = lower[sum_pos..].find('>')
    {
        let content_start = sum_pos + sum_open_rel + 1;
        if let Some(close_rel) = lower[content_start..].find("</summary") {
            let summary_text = &inner[content_start..content_start + close_rel];
            let after_close = lower[content_start + close_rel..]
                .find('>')
                .map(|p| content_start + close_rel + p + 1)
                .unwrap_or(content_start + close_rel);
            let raw_body = &inner[after_close..];
            let body = if raw_body.to_ascii_lowercase().contains("<p")
                || raw_body.to_ascii_lowercase().contains("<h")
            {
                rich_to_basic_html(raw_body)
            } else {
                raw_body.trim().to_string()
            };
            let summary = summary_text.trim();
            if body.is_empty() {
                return format!("<b>{summary}</b>");
            }
            return format!("<b>{summary}</b>\n{body}");
        }
    }
    rich_to_basic_html(inner)
}

/// Degrade rich-message HTML into plain Telegram HTML usable by `sendMessage`.
pub fn rich_to_basic_html(html: &str) -> String {
    let mut converter = HtmlConverter {
        out: String::with_capacity(html.len() + 16),
        skip_until: None,
    };
    converter.convert(html);
    let text = converter.out;
    let mut result = String::with_capacity(text.len());
    let mut run = 0usize;
    for ch in text.chars() {
        if ch == '\n' {
            run += 1;
            if run <= 2 {
                result.push('\n');
            }
        } else {
            run = 0;
            result.push(ch);
        }
    }
    result.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nl2br_paras_splits_blank_lines_into_paragraphs_and_single_breaks_into_br() {
        assert_eq!(nl2br_paras(""), "");
        assert_eq!(
            nl2br_paras("a\nb"),
            "<p>a<br>b</p>",
            "single newline joins lines with <br>"
        );
        assert_eq!(
            nl2br_paras("one\n\ntwo\n  \n three\n"),
            "<p>one</p><p>two</p><p>three</p>"
        );
        assert_eq!(
            nl2br_paras("用法：<code>/s 名字</code>\n例如：<code>/s 三上</code>"),
            "<p>用法：<code>/s 名字</code><br>例如：<code>/s 三上</code></p>"
        );
        assert_eq!(nl2br_paras(" \n\n "), "");
    }

    #[test]
    fn rich_block_helpers_wrap_without_escaping() {
        assert_eq!(rich_title("A & B"), "<h3>A & B</h3>");
        assert_eq!(rich_heading("h"), "<h4>h</h4>");
        assert_eq!(rich_para("p"), "<p>p</p>");
        assert_eq!(rich_footer("f"), "<footer>f</footer>");
        assert_eq!(rich_quote("q"), "<blockquote>q</blockquote>");
        assert_eq!(caption_title("t"), "<b>t</b>");
        assert_eq!(
            rich_details("S", "<p>B</p>", false),
            "<details><summary>S</summary><p>B</p></details>"
        );
        assert_eq!(
            rich_details("S", "<p>B</p>", true),
            "<details open><summary>S</summary><p>B</p></details>"
        );
    }

    #[test]
    fn rich_table_renders_rows_without_header_and_empty_input_is_empty() {
        assert_eq!(rich_table(&[]), "");
        let rows = vec![
            ("a".to_string(), "1".to_string()),
            ("b & c".to_string(), "2".to_string()),
        ];
        assert_eq!(
            rich_table(&rows),
            "<table bordered striped><tr><td>a</td><td>1</td></tr><tr><td>b & c</td><td>2</td></tr></table>"
        );
    }

    #[test]
    fn rich_to_basic_downgrades_headings_paragraphs_breaks_and_footer() {
        let html = "<h3>Title</h3><p>Line one</p><p>Line two<br/>next line</p><footer>Source · 2026</footer>";
        assert_eq!(
            rich_to_basic_html(html),
            "<b>Title</b>\n\nLine one\n\nLine two\nnext line\n\n<i>Source · 2026</i>"
        );
    }

    #[test]
    fn rich_to_basic_downgrades_details_to_summary_and_body() {
        let html = "<details><summary>Search</summary><p>/s <b>name</b></p><p>/fav</p></details><details open><summary>Help</summary><p>text</p></details>";
        assert_eq!(
            rich_to_basic_html(html),
            "<b>Search</b>\n/s <b>name</b>\n\n/fav\n<b>Help</b>\ntext"
        );
    }

    #[test]
    fn rich_to_basic_downgrades_table_rows_and_rules() {
        let html = "<p>Stats</p><table bordered striped><tr><td>作品</td><td>12</td></tr><tr><td>收藏</td><td>3</td></tr></table><hr/>";
        assert_eq!(rich_to_basic_html(html), "Stats\n\n作品 · 12\n收藏 · 3");
    }

    #[test]
    fn rich_to_basic_downgrades_lists_to_bullet_lines() {
        let html = "<ul><li>one</li><li><b>two</b></li></ul><ol><li>a</li><li>b<br>c</li></ol>";
        assert_eq!(
            rich_to_basic_html(html),
            "• one\n• <b>two</b>\n\n• a\n• b\nc"
        );
    }

    #[test]
    fn rich_to_basic_keeps_basic_inline_tags_and_nesting() {
        let html = "<h4>Head</h4><p><i>italic <b>bold</b></i> <code>/s</code> <a href=\"https://example.com\">link</a></p><p><u>u</u> <s>s</s> <tg-spoiler>sp</tg-spoiler></p><blockquote><p>quote</p></blockquote><pre>code</pre>";
        assert_eq!(
            rich_to_basic_html(html),
            "<b>Head</b>\n\n<i>italic <b>bold</b></i> <code>/s</code> <a href=\"https://example.com\">link</a>\n\n<u>u</u> <s>s</s> <tg-spoiler>sp</tg-spoiler>\n\n<blockquote>\n\nquote\n\n</blockquote>\n\n<pre>code\n\n</pre>",
        );
    }

    #[test]
    fn rich_to_basic_collapses_blank_lines_and_trims() {
        let html = "  <p>a</p><p>b</p><p>c</p><hr/><hr/>  ";
        assert_eq!(rich_to_basic_html(html), "a\n\nb\n\nc");
        assert_eq!(rich_to_basic_html(""), "");
    }
}
