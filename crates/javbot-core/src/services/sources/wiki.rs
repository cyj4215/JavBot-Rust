use crate::cache::TtlCache;
use crate::health::{source_fail, source_ok};
use crate::models::{SocialLink, WikiExtra};
use crate::rate_limiter::RateLimiter;
use crate::services::html_util::{selector, text_spaced};
use crate::services::http::HttpClient;
use crate::util::text::{contains_cjk, normalize_name};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use scraper::{ElementRef, Html};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::{Arc, LazyLock};

const QUOTE_SAFE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'_')
    .remove(b'.')
    .remove(b'-')
    .remove(b'~')
    .remove(b'/');

const BIO_MAX: usize = 220;
const BIO_SKIP_PREFIXES: &[&str] = &[
    "この記事",
    "この項目",
    "ウィキペディア",
    "本記事",
    "本条目的",
    "本條目",
    "此条目",
    "此條目",
    "This article",
    "This biography",
];

static BRACKET_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]+\]").unwrap());
static PUNCT_SPACE_BEFORE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s+([（「『【])").unwrap());
static PUNCT_SPACE_BEFORE2_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s+([、。，．・：；）」』】])").unwrap());
static PUNCT_SPACE_AFTER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([、。，．・：；）」』】])\s+").unwrap());
static ALIAS_PAREN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"（[^）]*）|\([^)]*\)").unwrap());
static ALIAS_SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[、,，/／]").unwrap());
static DATE_YMD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d{4})\s*[-年/.]\s*(\d{1,2})\s*[-月/.]\s*(\d{1,2})").unwrap());
static WIKIDATA_TIME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[+-](\d{4})-(\d{2})-(\d{2})T").unwrap());

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct WikiPage {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub lang: String,
}

#[derive(Debug, Clone, Default)]
struct WikiInfo {
    bio: String,
    birth_date: String,
    height: String,
    measurements: String,
    cup: String,
    birthplace: String,
    nationality: String,
    blood_type: String,
    nickname: String,
    occupation: String,
    genre: String,
    agency: String,
    contract: String,
    debut: String,
    active_years: String,
    hobby: String,
    awards: String,
    aliases: Vec<String>,
    socials: Vec<SocialLink>,
}

fn wiki_url_for(lang: &str, title: &str) -> String {
    let underscored = title.replace(' ', "_");
    format!(
        "https://{lang}.wikipedia.org/wiki/{}",
        utf8_percent_encode(&underscored, QUOTE_SAFE)
    )
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

fn is_particle(c: char) -> bool {
    "はがをにでとものやへ".contains(c)
}

fn is_particle_follow_allowed(c: char) -> bool {
    c.is_whitespace()
        || ('\u{4e00}'..='\u{9fff}').contains(&c)
        || ('\u{3040}'..='\u{30ff}').contains(&c)
        || c.is_ascii_alphanumeric()
}

fn remove_space_before_particles(t: &str) -> String {
    let chars: Vec<char> = t.chars().collect();
    let mut out = String::with_capacity(t.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            let start = i;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            let particle_ok = i < chars.len()
                && is_particle(chars[i])
                && (i + 1 >= chars.len() || is_particle_follow_allowed(chars[i + 1]));
            if !particle_ok {
                for c in &chars[start..i] {
                    out.push(*c);
                }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn remove_space_after_particles(t: &str) -> String {
    let chars: Vec<char> = t.chars().collect();
    let mut out = String::with_capacity(t.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            let prev_particle = i > 0 && is_particle(chars[i - 1]);
            if !prev_particle {
                while i < chars.len() && chars[i].is_whitespace() {
                    out.push(chars[i]);
                    i += 1;
                }
            } else {
                while i < chars.len() && chars[i].is_whitespace() {
                    i += 1;
                }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn format_g(v: f64) -> String {
    if !v.is_finite() {
        return format!("{v}");
    }
    if v == 0.0 {
        return "0".to_string();
    }
    let abs = v.abs();
    if (1e-4..1e6).contains(&abs) {
        let s = format!("{v:.6}");
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" || trimmed.is_empty() {
            "0".to_string()
        } else {
            trimmed.to_string()
        }
    } else {
        format!("{v:e}")
    }
}

pub struct WikiService {
    http: Arc<HttpClient>,
    wiki_page_cache: Arc<TtlCache>,
    wiki_limiter: Arc<RateLimiter>,
    wiki_user_agent: String,
}

impl WikiService {
    pub fn new(
        http: Arc<HttpClient>,
        wiki_page_cache: Arc<TtlCache>,
        wiki_limiter: Arc<RateLimiter>,
        wiki_user_agent: impl Into<String>,
    ) -> Self {
        Self {
            http,
            wiki_page_cache,
            wiki_limiter,
            wiki_user_agent: wiki_user_agent.into(),
        }
    }

    pub fn cache(&self) -> &Arc<TtlCache> {
        &self.wiki_page_cache
    }

    pub async fn wiki_page_by_lang(
        &self,
        topic: &str,
        from_lang: &str,
        to_lang: &str,
    ) -> Option<WikiPage> {
        let cache_key = ("wiki_page", topic, from_lang, to_lang);
        if let Some(cached) = self.wiki_page_cache.get(&cache_key) {
            match cached.as_object() {
                Some(obj) if obj.is_empty() => return None,
                Some(_) => {
                    if let Ok(page) = serde_json::from_value::<WikiPage>(cached) {
                        return Some(page);
                    }
                }
                None => {}
            }
        }
        let api_url = format!("https://{from_lang}.wikipedia.org/w/api.php");
        let headers = [("user-agent", self.wiki_user_agent.as_str())];
        let params = [
            ("action", "query"),
            ("format", "json"),
            ("titles", topic),
            ("redirects", "1"),
            ("prop", "info|langlinks"),
            ("inprop", "url"),
            ("lllang", to_lang),
            ("llprop", "url"),
        ];
        self.wiki_limiter.async_wait().await;
        let resp = match self
            .http
            .get_raw_with_query(&api_url, &params, &headers, None)
            .await
        {
            Ok(resp) => resp,
            Err(err) => {
                tracing::warn!("维基百科查询异常: {err}");
                source_fail("wiki", err);
                return None;
            }
        };
        if resp.status != 200 {
            let err = format!("http {}", resp.status);
            tracing::warn!("维基百科查询异常: {err}");
            source_fail("wiki", err);
            return None;
        }
        let data: Value = match serde_json::from_str(&resp.text) {
            Ok(v) => v,
            Err(err) => {
                tracing::warn!("维基百科响应解析失败: {err}");
                source_fail("wiki", format!("parse error: {err}"));
                return None;
            }
        };
        let page = data
            .get("query")
            .and_then(|q| q.get("pages"))
            .and_then(Value::as_object)
            .and_then(|pages| pages.values().next());
        let exists = page
            .map(|p| p.get("missing").is_none() && p.get("pageid").is_some())
            .unwrap_or(false);
        if !exists {
            source_ok("wiki");
            self.wiki_page_cache
                .set(&cache_key, Value::Object(Default::default()), None, true);
            return None;
        }
        let page = page.unwrap();
        let title = page
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or(topic)
            .to_string();
        let fullurl = page
            .get("fullurl")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| wiki_url_for(from_lang, &title));
        if let Some(langlinks) = page.get("langlinks").and_then(Value::as_array) {
            for ll in langlinks {
                let lang = ll.get("lang").and_then(Value::as_str).unwrap_or("");
                if lang == to_lang {
                    let linked_title = ll
                        .get("*")
                        .or_else(|| ll.get("title"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if !linked_title.is_empty() {
                        let linked_url = ll
                            .get("url")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| wiki_url_for(to_lang, &linked_title));
                        let result = WikiPage {
                            title: linked_title,
                            url: linked_url,
                            lang: lang.to_string(),
                        };
                        source_ok("wiki");
                        if let Ok(value) = serde_json::to_value(&result) {
                            self.wiki_page_cache.set(&cache_key, value, None, true);
                        }
                        return Some(result);
                    }
                }
            }
        }
        let result = WikiPage {
            title,
            url: fullurl,
            lang: from_lang.to_string(),
        };
        source_ok("wiki");
        if let Ok(value) = serde_json::to_value(&result) {
            self.wiki_page_cache.set(&cache_key, value, None, true);
        }
        Some(result)
    }

    pub async fn wiki_aliases(&self, name: &str) -> Vec<String> {
        let mut aliases: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut add = |v: &str| {
            let vv = normalize_name(v);
            if !vv.is_empty() && seen.insert(vv.clone()) {
                aliases.push(vv);
            }
        };
        if contains_cjk(name) {
            if let Some(p) = self.wiki_page_by_lang(name, "zh", "ja").await {
                add(&p.title);
            }
            if let Some(p) = self.wiki_page_by_lang(name, "zh", "en").await {
                add(&p.title);
            }
        } else if let Some(p) = self.wiki_page_by_lang(name, "en", "ja").await {
            add(&p.title);
        }
        aliases
    }

    pub async fn get_star_extra_info(&self, wiki_url: &str) -> WikiExtra {
        if wiki_url.is_empty() {
            return WikiExtra::default();
        }
        let from_wiki = self.extract_info_from_wikipedia(wiki_url).await;
        let from_wikidata = self.extract_info_from_wikidata(wiki_url).await;

        let birth_date = if !from_wiki.birth_date.is_empty() {
            from_wiki.birth_date.clone()
        } else {
            from_wikidata.birth_date.clone()
        };
        let height = if !from_wiki.height.is_empty() {
            from_wiki.height.clone()
        } else {
            from_wikidata.height.clone()
        };
        let measurements = if !from_wiki.measurements.is_empty() {
            from_wiki.measurements.clone()
        } else {
            from_wikidata.measurements.clone()
        };
        let cup = if !from_wiki.cup.is_empty() {
            from_wiki.cup.clone()
        } else {
            from_wikidata.cup.clone()
        };
        let mut socials: Vec<SocialLink> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for s in from_wikidata.socials.iter().chain(from_wiki.socials.iter()) {
            let url = s.url.trim().to_string();
            let label = s.label.trim().to_string();
            if url.is_empty() || !seen.insert(url.clone()) {
                continue;
            }
            socials.push(SocialLink { label, url });
        }
        socials.truncate(6);
        WikiExtra {
            bio: from_wiki.bio,
            birth_date,
            height,
            measurements,
            cup,
            birthplace: from_wiki.birthplace,
            nationality: from_wiki.nationality,
            blood_type: from_wiki.blood_type,
            nickname: from_wiki.nickname,
            occupation: from_wiki.occupation,
            genre: from_wiki.genre,
            agency: from_wiki.agency,
            contract: from_wiki.contract,
            debut: from_wiki.debut,
            active_years: from_wiki.active_years,
            hobby: from_wiki.hobby,
            awards: from_wiki.awards,
            aliases: from_wiki.aliases,
            socials,
        }
    }

    async fn extract_wikidata_entity_id(&self, wiki_url: &str) -> String {
        let parsed = match url::Url::parse(wiki_url) {
            Ok(u) => u,
            Err(_) => return String::new(),
        };
        let scheme = parsed.scheme().to_string();
        let host = match parsed.host_str() {
            Some(h) => h.to_string(),
            None => return String::new(),
        };
        let path = parsed.path().to_string();
        let Some((_, after)) = path.split_once("/wiki/") else {
            return String::new();
        };
        let title = percent_encoding::percent_decode_str(after)
            .decode_utf8_lossy()
            .trim()
            .to_string();
        if title.is_empty() {
            return String::new();
        }
        let api_url = format!("{scheme}://{host}/w/api.php");
        let headers = [("user-agent", self.wiki_user_agent.as_str())];
        let params = [
            ("action", "query"),
            ("prop", "pageprops"),
            ("titles", title.as_str()),
            ("redirects", "1"),
            ("format", "json"),
        ];
        self.wiki_limiter.async_wait().await;
        let resp = match self
            .http
            .get_raw_with_query(&api_url, &params, &headers, None)
            .await
        {
            Ok(r) => r,
            Err(_) => return String::new(),
        };
        if resp.status != 200 {
            return String::new();
        }
        let data: Value = match serde_json::from_str(&resp.text) {
            Ok(v) => v,
            Err(_) => return String::new(),
        };
        if let Some(pages) = data
            .get("query")
            .and_then(|q| q.get("pages"))
            .and_then(Value::as_object)
        {
            for page in pages.values() {
                if let Some(qid) = page
                    .get("pageprops")
                    .and_then(|p| p.get("wikibase_item"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    && !qid.is_empty()
                {
                    return qid.to_string();
                }
            }
        }
        String::new()
    }

    pub fn format_wikidata_time(raw: &str) -> String {
        match WIKIDATA_TIME_RE.captures(raw) {
            Some(caps) => format!("{}-{}-{}", &caps[1], &caps[2], &caps[3]),
            None => String::new(),
        }
    }

    pub fn clean_wiki_text(text: &str) -> String {
        let t = BRACKET_RE.replace_all(text, "").to_string();
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        let t = PUNCT_SPACE_BEFORE_RE.replace_all(&t, "$1").to_string();
        let t = PUNCT_SPACE_BEFORE2_RE.replace_all(&t, "$1").to_string();
        let t = PUNCT_SPACE_AFTER_RE.replace_all(&t, "$1").to_string();
        let t = remove_space_before_particles(&t);
        let t = remove_space_after_particles(&t);
        t.trim().to_string()
    }

    async fn extract_info_from_wikidata(&self, wiki_url: &str) -> WikiInfo {
        let mut info = WikiInfo::default();
        let qid = self.extract_wikidata_entity_id(wiki_url).await;
        if qid.is_empty() {
            return info;
        }
        self.wiki_limiter.async_wait().await;
        let url = format!("https://www.wikidata.org/wiki/Special:EntityData/{qid}.json");
        let headers = [("user-agent", self.wiki_user_agent.as_str())];
        let resp = match self.http.get_raw(&url, &headers, None).await {
            Ok(r) => r,
            Err(_) => return info,
        };
        if resp.status != 200 {
            return info;
        }
        let data: Value = match serde_json::from_str(&resp.text) {
            Ok(v) => v,
            Err(_) => return info,
        };
        let entity = data
            .get("entities")
            .and_then(|e| e.get(&qid))
            .cloned()
            .unwrap_or(Value::Null);
        let claims = match entity.get("claims").and_then(Value::as_object) {
            Some(c) => c.clone(),
            None => return info,
        };
        let claim_str = |pid: &str| -> String {
            if let Some(items) = claims.get(pid).and_then(Value::as_array) {
                for item in items {
                    let dv = item
                        .get("mainsnak")
                        .and_then(|m| m.get("datavalue"))
                        .and_then(|d| d.get("value"));
                    if let Some(s) = dv.and_then(Value::as_str) {
                        return s.trim().to_string();
                    }
                }
            }
            String::new()
        };
        if let Some(items) = claims.get("P569").and_then(Value::as_array) {
            for item in items {
                let dv = item
                    .get("mainsnak")
                    .and_then(|m| m.get("datavalue"))
                    .and_then(|d| d.get("value"))
                    .cloned()
                    .unwrap_or(Value::Null);
                let time = dv.get("time").and_then(Value::as_str).unwrap_or("");
                let birth = Self::format_wikidata_time(time);
                if !birth.is_empty() {
                    info.birth_date = birth;
                    break;
                }
            }
        }
        if let Some(items) = claims.get("P2048").and_then(Value::as_array) {
            for item in items {
                let dv = item
                    .get("mainsnak")
                    .and_then(|m| m.get("datavalue"))
                    .and_then(|d| d.get("value"))
                    .cloned()
                    .unwrap_or(Value::Null);
                let amount_raw = dv
                    .get("amount")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| dv.get("amount").map(|v| v.to_string()))
                    .unwrap_or_default();
                if amount_raw.is_empty() {
                    continue;
                }
                let Ok(amount) = amount_raw.parse::<f64>() else {
                    continue;
                };
                let amount = amount.abs();
                let unit = dv.get("unit").and_then(Value::as_str).unwrap_or("");
                if unit.ends_with("/Q11573") {
                    info.height = format!("{} cm", (amount * 100.0).round() as i64);
                } else {
                    info.height = format_g(amount);
                }
                break;
            }
        }
        let social_map: [(&str, &str, &str); 5] = [
            ("P2002", "X/Twitter", "https://x.com/{v}"),
            ("P2003", "Instagram", "https://www.instagram.com/{v}"),
            ("P7085", "TikTok", "https://www.tiktok.com/@{v}"),
            ("P2397", "YouTube", "https://www.youtube.com/channel/{v}"),
            ("P856", "官网", "{v}"),
        ];
        let mut socials: Vec<SocialLink> = Vec::new();
        for (pid, label, tpl) in social_map {
            let mut raw = claim_str(pid);
            if raw.is_empty() {
                continue;
            }
            raw = raw.trim().to_string();
            if (pid == "P2002" || pid == "P2003" || pid == "P7085") && raw.starts_with('@') {
                raw = raw[1..].to_string();
            }
            let url = tpl.replace("{v}", &raw);
            socials.push(SocialLink {
                label: label.to_string(),
                url,
            });
        }
        info.socials = socials;
        info
    }

    async fn extract_info_from_wikipedia(&self, wiki_url: &str) -> WikiInfo {
        let mut info = WikiInfo::default();
        self.wiki_limiter.async_wait().await;
        let headers = [("user-agent", self.wiki_user_agent.as_str())];
        let resp = match self.http.get_raw(wiki_url, &headers, None).await {
            Ok(r) => r,
            Err(_) => return info,
        };
        if resp.status != 200 {
            return info;
        }
        let doc = Html::parse_document(&resp.text);
        let mut paragraphs: Vec<ElementRef> =
            doc.select(&selector("div.mw-parser-output > p")).collect();
        if paragraphs.is_empty() {
            paragraphs = doc.select(&selector("div.mw-parser-output p")).collect();
        }
        for p in paragraphs {
            let bio = Self::clean_wiki_text(&text_spaced(&p));
            let len = bio.chars().count();
            if len >= 20
                && !BIO_SKIP_PREFIXES
                    .iter()
                    .any(|prefix| bio.starts_with(prefix))
            {
                info.bio = if len <= BIO_MAX {
                    bio
                } else {
                    let prefix: String = bio.chars().take(BIO_MAX - 1).collect();
                    format!("{}…", prefix.trim_end())
                };
                break;
            }
        }

        let infobox = doc.select(&selector("table")).find(|t| {
            t.attr("class")
                .map(|c| c.to_lowercase().contains("infobox"))
                .unwrap_or(false)
        });
        let Some(infobox) = infobox else {
            return info;
        };

        for row in infobox.select(&selector("tr")) {
            let Some(th) = row.select(&selector("th")).next() else {
                continue;
            };
            let Some(td) = row.select(&selector("td")).next() else {
                continue;
            };
            let label = Self::clean_wiki_text(&text_spaced(&th));
            let value = Self::clean_wiki_text(&text_spaced(&td));
            if value.is_empty() {
                continue;
            }
            if contains_any(
                &label,
                &[
                    "出生地",
                    "出身地",
                    "出生地點",
                    "Place of birth",
                    "Birthplace",
                ],
            ) {
                if info.birthplace.is_empty() {
                    info.birthplace = value;
                }
            } else if contains_any(&label, &["出生", "生年月日", "誕生日", "Born"]) {
                if info.birth_date.is_empty() {
                    if let Some(caps) = DATE_YMD_RE.captures(&value) {
                        let y: i32 = caps[1].parse().unwrap_or(0);
                        let m: u32 = caps[2].parse().unwrap_or(0);
                        let d: u32 = caps[3].parse().unwrap_or(0);
                        info.birth_date = format!("{y:04}-{m:02}-{d:02}");
                    } else {
                        info.birth_date = value;
                    }
                }
            } else if contains_any(&label, &["身高", "身長", "Height"]) {
                if info.height.is_empty() {
                    let v = value
                        .split(" / ")
                        .next()
                        .unwrap_or(&value)
                        .split('/')
                        .next()
                        .unwrap_or(&value)
                        .trim()
                        .to_string();
                    info.height = if v.is_empty() { value } else { v };
                }
            } else if contains_any(
                &label,
                &["三围", "スリーサイズ", "BWH", "Bust", "Waist", "Hip"],
            ) {
                if info.measurements.is_empty() {
                    info.measurements = value;
                }
            } else if contains_any(
                &label,
                &[
                    "罩杯",
                    "カップ",
                    "ブラサイズ",
                    "胸罩尺寸",
                    "Cup",
                    "Bra size",
                ],
            ) && info.cup.is_empty()
            {
                info.cup = value;
            } else if contains_any(&label, &["愛称", "昵称", "暱稱", "Nickname"]) {
                if info.nickname.is_empty() {
                    info.nickname = value;
                }
            } else if contains_any(&label, &["別名", "别名", "Alias", "Aliases"]) {
                if info.aliases.is_empty() {
                    let alias_text = ALIAS_PAREN_RE.replace_all(&value, "");
                    info.aliases = ALIAS_SPLIT_RE
                        .split(&alias_text)
                        .map(|part| part.trim().to_string())
                        .filter(|part| !part.is_empty())
                        .collect();
                }
            } else if contains_any(&label, &["国籍", "國籍", "Nationality"]) {
                if info.nationality.is_empty() {
                    info.nationality = value;
                }
            } else if contains_any(&label, &["血型", "血液型", "Blood type"]) {
                if info.blood_type.is_empty() {
                    info.blood_type = value;
                }
            } else if contains_any(&label, &["職業", "职业", "Occupation"]) {
                if info.occupation.is_empty() {
                    info.occupation = value;
                }
            } else if contains_any(&label, &["ジャンル", "类型", "類型", "Genre"]) {
                if info.genre.is_empty() {
                    info.genre = value;
                }
            } else if contains_any(
                &label,
                &[
                    "所属事務所",
                    "所屬事務所",
                    "事务所",
                    "事務所",
                    "经纪公司",
                    "經紀公司",
                    "Agency",
                    "Management",
                ],
            ) {
                if info.agency.is_empty() {
                    info.agency = value;
                }
            } else if contains_any(
                &label,
                &["専属契約", "專屬契約", "专属合约", "專屬合約", "Contract"],
            ) {
                if info.contract.is_empty() {
                    info.contract = value;
                }
            } else if contains_any(&label, &["趣味", "兴趣", "興趣", "Hobby", "Hobbies"]) {
                if info.hobby.is_empty() {
                    info.hobby = value;
                }
            } else if contains_any(&label, &["受賞", "获奖", "獲獎", "Award", "Awards"]) {
                if info.awards.is_empty() {
                    info.awards = value;
                }
            } else if contains_any(&label, &["出道", "デビュー", "Debut"]) {
                if info.debut.is_empty() {
                    info.debut = value;
                }
            } else if contains_any(
                &label,
                &[
                    "活跃年代",
                    "活躍年代",
                    "活動期間",
                    "出演期間",
                    "出演期间",
                    "Years active",
                ],
            ) && info.active_years.is_empty()
            {
                info.active_years = value;
            }
        }

        let mut socials: Vec<SocialLink> = Vec::new();
        let mut seen_urls: HashSet<String> = HashSet::new();
        for a in infobox.select(&selector("a[href]")) {
            let mut href = a.attr("href").unwrap_or("").trim().to_string();
            if href.starts_with("//") {
                href = format!("https:{href}");
            }
            if !href.starts_with("http") {
                continue;
            }
            let lower = href.to_lowercase();
            let is_social = [
                "x.com/",
                "twitter.com/",
                "instagram.com/",
                "tiktok.com/",
                "youtube.com/",
            ]
            .iter()
            .any(|k| lower.contains(k));
            if !is_social || !seen_urls.insert(href.clone()) {
                continue;
            }
            let mut label = "链接";
            if href.contains("x.com") || href.contains("twitter.com") {
                label = "X/Twitter";
            } else if href.contains("instagram.com") {
                label = "Instagram";
            } else if href.contains("tiktok.com") {
                label = "TikTok";
            } else if href.contains("youtube.com") {
                label = "YouTube";
            }
            socials.push(SocialLink {
                label: label.to_string(),
                url: href,
            });
        }
        info.socials = socials;
        info
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_wiki_text_compacts_punctuation() {
        let raw = "三上悠亜 （みかみ ゆあ、本名： 鬼頭 桃菜） は";
        assert_eq!(
            WikiService::clean_wiki_text(raw),
            "三上悠亜（みかみ ゆあ、本名：鬼頭 桃菜）は"
        );
    }

    #[test]
    fn clean_wiki_text_compacts_particles() {
        let raw = "日本 の タレント 、YouTuber 。 みかみ ゆあ";
        assert_eq!(
            WikiService::clean_wiki_text(raw),
            "日本のタレント、YouTuber。みかみ ゆあ"
        );
    }

    #[test]
    fn format_wikidata_time_works() {
        assert_eq!(
            WikiService::format_wikidata_time("+1993-08-19T00:00:00Z"),
            "1993-08-19"
        );
        assert_eq!(
            WikiService::format_wikidata_time("-1900-01-01T00:00:00Z"),
            "1900-01-01"
        );
        assert_eq!(WikiService::format_wikidata_time(""), "");
    }
}
