use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use std::collections::HashMap;

pub const NAV_PAGES: &[&str] = &[
    "menu", "search", "profile", "works", "magnet", "favlist", "favindex", "rank", "rookie",
    "hist", "help", "settings",
];
pub const NAV_PARAM_KEYS: &[&str] = &["src", "page", "sort", "limit"];

const ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'_')
    .remove(b'.')
    .remove(b'-')
    .remove(b'~')
    .remove(b'/');

pub fn encode_nav(page: &str, params: &[(&str, &str)]) -> String {
    let mut parts = vec![format!("nav:page:{page}")];
    for (key, value) in params {
        parts.push(utf8_percent_encode(key, ENCODE_SET).to_string());
        parts.push(utf8_percent_encode(value, ENCODE_SET).to_string());
    }
    parts.join(":")
}

pub fn decode_nav(data: &str) -> Option<(String, HashMap<String, String>)> {
    let rest = data.strip_prefix("nav:page:")?;
    if rest.is_empty() {
        return None;
    }
    let segments: Vec<&str> = rest.split(':').collect();
    let page = segments[0].to_string();
    if !NAV_PAGES.contains(&page.as_str()) {
        return None;
    }
    let pairs = &segments[1..];
    if !pairs.len().is_multiple_of(2) {
        return None;
    }
    let mut params = HashMap::new();
    for chunk in pairs.chunks(2) {
        let key = percent_decode(chunk[0]);
        let value = percent_decode(chunk[1]);
        if key.is_empty() || !NAV_PARAM_KEYS.contains(&key.as_str()) {
            return None;
        }
        params.insert(key, value);
    }
    Some((page, params))
}

fn percent_decode(input: &str) -> String {
    percent_encoding::percent_decode_str(input)
        .decode_utf8_lossy()
        .into_owned()
}

pub fn nav_page(page: &str) -> String {
    encode_nav(page, &[])
}

pub fn nav_page_param(page: &str, key: &str, value: &str) -> String {
    encode_nav(page, &[(key, value)])
}
