use crate::formatters::ui::TranslateFn;
use crate::models::{JavBusWork, MergedWork};
use crate::util::html::escape_html;
use url::Url;

pub trait WorkLike {
    fn id(&self) -> &str;
    fn date(&self) -> &str;
}

impl WorkLike for JavBusWork {
    fn id(&self) -> &str {
        &self.id
    }
    fn date(&self) -> &str {
        &self.date
    }
}

impl WorkLike for MergedWork {
    fn id(&self) -> &str {
        &self.id
    }
    fn date(&self) -> &str {
        &self.date
    }
}

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

pub fn work_metadata<W: WorkLike + ?Sized>(work: &W, translate: TranslateFn<'_>) -> Vec<String> {
    let mut lines = Vec::new();
    let id = work.id().trim();
    if !id.is_empty() {
        let code = format!("<code>{}</code>", escape_html(&take_chars(id, 80)));
        lines.push(translate("work_code", &[&code]));
    }
    let unknown = translate("work_date_unknown", &[]);
    let raw_date = work.date().trim();
    let date = if raw_date.is_empty() || raw_date == "未知" || raw_date == unknown {
        unknown
    } else {
        raw_date.to_string()
    };
    lines.push(translate(
        "work_released",
        &[&escape_html(&take_chars(&date, 48))],
    ));
    lines
}

pub fn work_source_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace()) {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    if parsed.host_str().is_none_or(|host| host.is_empty()) {
        return None;
    }
    Some(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf(key: &str, args: &[&str]) -> String {
        let template = match key {
            "work_code" => "🆔 编号：{}",
            "work_released" => "发行：{}",
            "work_date_unknown" => "未知日期",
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
    fn metadata_for_merged_work() {
        let work = MergedWork {
            id: "SSIS-123".to_string(),
            date: "2024-06-15".to_string(),
            ..Default::default()
        };
        let lines = work_metadata(&work, &tf);
        assert_eq!(
            lines,
            vec!["🆔 编号：<code>SSIS-123</code>", "发行：2024-06-15"]
        );
    }

    #[test]
    fn metadata_unknown_date_and_html_escape() {
        let work = JavBusWork {
            id: " <b>ID</b> ".to_string(),
            date: "".to_string(),
            ..Default::default()
        };
        let lines = work_metadata(&work, &tf);
        assert_eq!(
            lines,
            vec![
                "🆔 编号：<code>&lt;b&gt;ID&lt;/b&gt;</code>".to_string(),
                "发行：未知日期".to_string()
            ]
        );
        let unknown = MergedWork {
            id: "".to_string(),
            date: "未知".to_string(),
            ..Default::default()
        };
        let lines = work_metadata(&unknown, &tf);
        assert_eq!(lines, vec!["发行：未知日期".to_string()]);
    }

    #[test]
    fn source_url_validation() {
        assert_eq!(
            work_source_url(" https://example.com/av "),
            Some("https://example.com/av".to_string())
        );
        assert_eq!(
            work_source_url("http://example.com"),
            Some("http://example.com".to_string())
        );
        assert_eq!(work_source_url("javascript:alert(1)"), None);
        assert_eq!(work_source_url("https://"), None);
        assert_eq!(work_source_url("http://exa mple.com"), None);
        assert_eq!(work_source_url(""), None);
    }
}
