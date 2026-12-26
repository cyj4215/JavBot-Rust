use once_cell::sync::Lazy;
use serde_json::Value;
use std::collections::HashMap;

pub const LANG_ZH: &str = "zh_CN";
pub const LANG_EN: &str = "en_US";
pub const LANG_JA: &str = "ja_JP";
pub const SUPPORTED_LANGUAGES: [&str; 3] = [LANG_ZH, LANG_EN, LANG_JA];
pub const DEFAULT_LANG: &str = LANG_ZH;

static LOCALES: Lazy<HashMap<String, HashMap<String, String>>> = Lazy::new(|| {
    let mut map = HashMap::new();
    for (code, text) in [
        (LANG_ZH, include_str!("../../locales/zh_CN.json")),
        (LANG_EN, include_str!("../../locales/en_US.json")),
        (LANG_JA, include_str!("../../locales/ja_JP.json")),
    ] {
        let parsed: Value = serde_json::from_str(text).unwrap_or(Value::Object(Default::default()));
        let mut dict = HashMap::new();
        if let Some(obj) = parsed.as_object() {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    dict.insert(k.clone(), s.to_string());
                }
            }
        }
        map.insert(code.to_string(), dict);
    }
    map
});

pub fn detect_language(language_code: Option<&str>, default: &str) -> String {
    let Some(language_code) = language_code else {
        return default.to_string();
    };
    if language_code.trim().is_empty() {
        return default.to_string();
    }
    let normalized = language_code.trim().to_lowercase().replace('_', "-");
    let prefix = normalized.split('-').next().unwrap_or("");
    match prefix {
        "zh" => LANG_ZH.to_string(),
        "ja" => LANG_JA.to_string(),
        "en" => LANG_EN.to_string(),
        _ => default.to_string(),
    }
}

#[derive(Clone, Debug)]
pub struct I18nService {
    default_lang: String,
}

impl I18nService {
    pub fn new(default_lang: &str) -> Self {
        let default = if SUPPORTED_LANGUAGES.contains(&default_lang) {
            default_lang.to_string()
        } else {
            LANG_ZH.to_string()
        };
        Self {
            default_lang: default,
        }
    }

    pub fn default_lang(&self) -> &str {
        &self.default_lang
    }

    pub fn supported_languages(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        map.insert(LANG_ZH.to_string(), "中文".to_string());
        map.insert(LANG_EN.to_string(), "English".to_string());
        map.insert(LANG_JA.to_string(), "日本語".to_string());
        map
    }

    pub fn is_supported(&self, lang: &str) -> bool {
        SUPPORTED_LANGUAGES.contains(&lang)
    }

    fn raw_lookup(&self, key: &str, lang: &str) -> String {
        let language = if SUPPORTED_LANGUAGES.contains(&lang) {
            lang
        } else {
            &self.default_lang
        };
        let Some(locale) = LOCALES.get(language) else {
            return key.to_string();
        };
        if let Some(text) = locale.get(key) {
            return text.clone();
        }
        LOCALES
            .get(&self.default_lang)
            .and_then(|fallback| fallback.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }

    pub fn t(&self, key: &str, lang: &str) -> String {
        self.raw_lookup(key, lang)
    }

    pub fn tf(&self, key: &str, lang: &str, args: &[&str]) -> String {
        let template = self.raw_lookup(key, lang);
        format_placeholders(&template, args)
    }

    pub fn t_owned(&self, key: &str, lang: &str, args: &[String]) -> String {
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        self.tf(key, lang, &refs)
    }
}

fn format_placeholders(template: &str, args: &[&str]) -> String {
    if args.is_empty() {
        return template.to_string();
    }
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    let mut arg_index = 0usize;
    while let Some(ch) = chars.next() {
        if ch == '{' {
            if matches!(chars.peek(), Some('{')) {
                chars.next();
                out.push('{');
                continue;
            }
            if matches!(chars.peek(), Some('}')) {
                chars.next();
                if arg_index < args.len() {
                    out.push_str(args[arg_index]);
                    arg_index += 1;
                } else {
                    return template.to_string();
                }
                continue;
            }
        } else if ch == '}' && matches!(chars.peek(), Some('}')) {
            chars.next();
            out.push('}');
            continue;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_languages_have_the_same_keys() {
        let zh = LOCALES.get(LANG_ZH).expect("zh_CN locale");
        for lang in [LANG_EN, LANG_JA] {
            let other = LOCALES.get(lang).expect("locale");
            let mut missing: Vec<&String> =
                zh.keys().filter(|key| !other.contains_key(*key)).collect();
            let mut extra: Vec<&String> =
                other.keys().filter(|key| !zh.contains_key(*key)).collect();
            missing.sort();
            extra.sort();
            assert!(
                missing.is_empty() && extra.is_empty(),
                "{lang}: missing={missing:?} extra={extra:?}"
            );
        }
    }

    #[test]
    fn shelf_system_keys_exist_in_every_language() {
        let required = [
            "tag_main",
            "tag_search",
            "tag_profile",
            "tag_works",
            "tag_work",
            "tag_magnets",
            "tag_favorites",
            "tag_favlatest",
            "tag_history",
            "tag_rank",
            "tag_rookie",
            "tag_help",
            "tag_settings",
            "tag_stats",
            "tag_series",
            "tag_push",
            "tag_digest",
            "tag_report",
            "push_digest_hint",
            "report_subtitle",
            "menu_favlatest",
            "menu_series",
            "menu_stats",
            "menu_export",
            "settings_push_hint",
            "stats_subtitle",
            "series_count",
            "magnet_tag_subs",
            "bot_short_description",
            "bot_description",
            "fav_search_title",
            "fav_search_prompt",
            "fav_search_prompt_hint",
            "fav_search_query",
            "fav_search_matches",
            "fav_search_empty",
            "fav_search_empty_hint",
            "fav_search_again",
            "fav_search_again_btn",
            "fav_search_global",
            "fav_index_hint",
            "fav_index_btn",
        ];
        for lang in SUPPORTED_LANGUAGES {
            let locale = LOCALES.get(lang).expect("locale");
            for key in required {
                let value = locale
                    .get(key)
                    .unwrap_or_else(|| panic!("{lang} missing {key}"));
                assert!(!value.trim().is_empty(), "{lang} has empty {key}");
            }
        }
    }

    #[test]
    fn cache_notes_are_plain_text_without_markup() {
        // `handlers::rank` / `handlers::magnet` wrap these notes in `<i>…</i>`
        // themselves, so the locale values must stay plain text (no nested tags).
        for key in ["rank_cached", "magnet_cached_note", "magnet_stale_note"] {
            for lang in SUPPORTED_LANGUAGES {
                let value = LOCALES
                    .get(lang)
                    .and_then(|locale| locale.get(key))
                    .unwrap_or_else(|| panic!("{lang} missing {key}"));
                assert!(
                    !value.contains('<') && !value.contains('>'),
                    "{lang} {key} must be plain text: {value}"
                );
            }
        }
    }
}
