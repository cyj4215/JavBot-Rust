pub const DIVIDER: &str = "━━━━━━━━━━━━━━━━";

pub type TranslateFn<'a> = &'a (dyn Fn(&str, &[&str]) -> String + Send + Sync);

pub fn page_header(title: &str, subtitle: Option<&str>) -> String {
    let mut lines = vec![format!("<b>{title}</b>")];
    if let Some(subtitle) = subtitle
        && !subtitle.is_empty()
    {
        lines.push(format!("<i>{subtitle}</i>"));
    }
    lines.push(DIVIDER.to_string());
    lines.join("\n")
}

pub fn section(title: &str, lines: &[String]) -> String {
    let mut out = vec![format!("<b>{title}</b>")];
    out.extend(lines.iter().filter(|l| !l.is_empty()).cloned());
    out.join("\n")
}

pub fn join_blocks(blocks: &[String]) -> String {
    blocks
        .iter()
        .map(|b| b.trim())
        .filter(|b| !b.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}
