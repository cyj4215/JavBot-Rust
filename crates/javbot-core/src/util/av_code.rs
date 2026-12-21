use crate::models::MagnetLink;
use regex::Regex;
use std::sync::LazyLock;

static AV_CODE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:FC2[-_ ]?PPV[-_ ]?\d{3,7}|\d{6}[-_]\d{3,4}|[A-Z]{2,8}(?:[-_]\d{2,6}| \d{3,6}))\b").unwrap()
});

/// Return the first AV code in text, normalized uppercase.
pub fn extract_av_code(text: Option<&str>) -> Option<String> {
    let text = text.unwrap_or("");
    let m = AV_CODE_RE.find(text)?;
    let upper = m.as_str().to_uppercase();
    let fc2_re = Regex::new(r"^FC2[-_ ]?PPV[-_ ]?(\d+)$").unwrap();
    if let Some(caps) = fc2_re.captures(&upper) {
        return Some(format!("FC2-PPV-{}", &caps[1]));
    }
    if Regex::new(r"^\d{6}[-_]\d{3,4}$").unwrap().is_match(&upper) {
        return Some(upper);
    }
    let sep_re = Regex::new(r"[-_ ]").unwrap();
    Some(sep_re.replace_all(&upper, "-").into_owned())
}

pub fn contains_av_code(text: Option<&str>) -> bool {
    extract_av_code(text).is_some()
}

fn title_has(title: &str, token: &str) -> bool {
    let pat = format!(r"(?i)\b{}\b", regex::escape(token));
    Regex::new(&pat)
        .map(|re| re.is_match(title))
        .unwrap_or(false)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MagnetFilters {
    pub resolutions: Vec<String>,
    pub flags: Vec<String>,
    pub formats: Vec<String>,
}

impl MagnetFilters {
    const RESOLUTIONS: &'static [&'static str] = &["720p", "1080p", "4K", "2160p"];
    const FLAGS: &'static [&'static str] = &["中字", "无码"];
    const FORMATS: &'static [&'static str] = &["mp4", "mkv"];

    fn flag_aliases(flag: &str) -> &'static [&'static str] {
        match flag {
            "中字" => &["中字", "中文字幕"],
            "无码" => &["无码"],
            _ => &[],
        }
    }

    pub fn from_text(text: Option<&str>) -> Self {
        let raw = text.unwrap_or("");
        let lower = raw.to_lowercase();
        let resolutions = Self::RESOLUTIONS
            .iter()
            .filter(|t| lower.contains(&t.to_lowercase()))
            .map(|s| (*s).to_string())
            .collect();
        let flags = Self::FLAGS
            .iter()
            .filter(|t| Self::flag_aliases(t).iter().any(|alt| raw.contains(alt)))
            .map(|s| (*s).to_string())
            .collect();
        let formats = Self::FORMATS
            .iter()
            .filter(|t| lower.contains(**t))
            .map(|s| (*s).to_string())
            .collect();
        Self {
            resolutions,
            flags,
            formats,
        }
    }

    pub fn active(&self) -> bool {
        !(self.resolutions.is_empty() && self.flags.is_empty() && self.formats.is_empty())
    }

    pub fn label(&self) -> String {
        self.resolutions
            .iter()
            .chain(self.flags.iter())
            .chain(self.formats.iter())
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn matches(&self, item: &MagnetLink) -> bool {
        let title = item.title.to_lowercase();
        let tags = &item.tags;
        let res_ok = self.resolutions.is_empty()
            || self
                .resolutions
                .iter()
                .any(|t| title_has(&title, &t.to_lowercase()));
        let flag_ok = self.flags.is_empty()
            || self.flags.iter().any(|flag| {
                tags.contains(flag)
                    || Self::flag_aliases(flag)
                        .iter()
                        .any(|alt| title.contains(*alt))
            });
        let fmt_ok = self.formats.is_empty() || self.formats.iter().any(|t| title_has(&title, t));
        res_ok && flag_ok && fmt_ok
    }

    pub fn apply(&self, items: &[MagnetLink]) -> Vec<MagnetLink> {
        if items.is_empty() {
            return Vec::new();
        }
        let mut filtered: Vec<MagnetLink> = if self.active() {
            items
                .iter()
                .filter(|it| self.matches(it))
                .cloned()
                .collect()
        } else {
            items.to_vec()
        };
        filtered.sort_by_key(|a| std::cmp::Reverse(a.seeders));
        filtered
    }
}

pub fn split_av_query(text: Option<&str>) -> (Option<String>, MagnetFilters) {
    (extract_av_code(text), MagnetFilters::from_text(text))
}
