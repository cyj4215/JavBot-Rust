use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

static CJK_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\u{3400}-\u{9fff}]").unwrap());

/// Unicode NFKC normalize + strip.
pub fn normalize_name(name: &str) -> String {
    name.nfkc().collect::<String>().trim().to_string()
}

/// Check if text contains CJK characters.
pub fn contains_cjk(text: &str) -> bool {
    CJK_RE.is_match(text)
}
