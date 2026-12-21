use crate::cache::TtlCache;
use crate::health::{source_fail, source_ok};
use crate::models::{ActorSearchResult, MagnetLink, MissavWork};
use crate::services::html_util::{doc_text_spaced, selector, text_no_sep, text_spaced};
use crate::services::http::HttpClient;
use ferrous_opencc::OpenCC;
use ferrous_opencc::config::BuiltinConfig;
use parking_lot::Mutex;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use scraper::Html;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

pub const MISSAV_BASE_URL: &str = "https://missav.ai";
pub const DEFAULT_MISSAV_CACHE_TTL: i64 = 21600;
const FETCH_TIMEOUT_SECS: u64 = 20;
const DENIED_COOLDOWN_SECS: u64 = 300;
const MIN_HTML_LEN: usize = 5000;

const QUOTE_SAFE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'_')
    .remove(b'.')
    .remove(b'-')
    .remove(b'~')
    .remove(b'/');

fn quote_segment(s: &str) -> String {
    utf8_percent_encode(s, QUOTE_SAFE).to_string()
}

static RANKING_ACTOR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"/actresses/([^/?#]+)").unwrap());
static DATE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"20\d\d-\d\d-\d\d").unwrap());
static BLOCK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*?)\s*[\d,]+\s*條影片$").unwrap());

fn jp_to_cn_char(c: char) -> char {
    match c {
        '亜' | '亞' => '亚',
        '絵' | '繪' => '绘',
        '澤' | '沢' => '泽',
        '實' | '実' => '实',
        '結' => '结',
        '優' => '优',
        '愛' => '爱',
        '麗' => '丽',
        '髙' => '高',
        '橋' => '桥',
        '島' | '嶋' => '岛',
        '淵' | '渕' => '渊',
        '濱' | '濵' => '滨',
        '邊' => '边',
        '櫻' | '桜' => '樱',
        '釈' => '释',
        '竜' => '龙',
        '姫' => '姬',
        '斎' => '斋',
        '塩' => '盐',
        '瀬' => '濑',
        _ => c,
    }
}

fn jp_to_trad_char(c: char) -> char {
    match c {
        '釈' => '釋',
        '亜' => '亞',
        '絵' => '繪',
        '沢' => '澤',
        '実' => '實',
        '渕' => '淵',
        '竜' => '龍',
        '辺' => '邊',
        '斎' => '齋',
        '姫' => '姬',
        '嶋' => '島',
        '濵' => '濱',
        '桜' => '櫻',
        '塩' => '鹽',
        '瀬' => '瀨',
        '遙' => '遥',
        _ => c,
    }
}

fn translate_jp_to_cn(text: &str) -> String {
    text.chars().map(jp_to_cn_char).collect()
}

fn translate_jp_to_trad(text: &str) -> String {
    text.chars().map(jp_to_trad_char).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Entry {
    Ranking,
    WorkSearch,
    WorkDetail,
    ActressSearch,
}

impl Entry {
    fn as_str(self) -> &'static str {
        match self {
            Entry::Ranking => "ranking",
            Entry::WorkSearch => "work_search",
            Entry::WorkDetail => "work_detail",
            Entry::ActressSearch => "actress_search",
        }
    }
}

enum RetryState {
    CoolDown(Instant),
    Probe,
}

/// missav.ai（javbus 系镜像）作品详情 / 磁力 / 演员兜底。
pub struct MissavService {
    cache: Arc<TtlCache>,
    client: Arc<HttpClient>,
    to_simplified: Option<OpenCC>,
    retry_at: Mutex<HashMap<Entry, RetryState>>,
}

impl MissavService {
    pub fn new(cache: Arc<TtlCache>, client: Arc<HttpClient>) -> Self {
        let to_simplified = OpenCC::from_config(BuiltinConfig::T2s).ok();
        Self {
            cache,
            client,
            to_simplified,
            retry_at: Mutex::new(HashMap::new()),
        }
    }

    fn norm(&self, text: &str) -> String {
        let converted = match &self.to_simplified {
            Some(conv) => conv.convert(text),
            None => text.to_string(),
        };
        translate_jp_to_cn(&converted)
    }

    async fn fetch(&self, url: &str, entry: Entry) -> Option<String> {
        let mut probing = false;
        {
            let mut retry = self.retry_at.lock();
            match retry.get(&entry) {
                Some(RetryState::CoolDown(until)) => {
                    if Instant::now() < *until {
                        return None;
                    }
                    retry.insert(entry, RetryState::Probe);
                    probing = true;
                }
                Some(RetryState::Probe) => return None,
                None => {}
            }
        }

        let source = format!("missav.{}", entry.as_str());
        let mut denied = false;
        let mut html: Option<String> = None;
        let error: Option<String>;

        match self
            .client
            .get_raw(url, &[], Some(Duration::from_secs(FETCH_TIMEOUT_SECS)))
            .await
        {
            Ok(resp) => {
                if resp.status == 403 {
                    denied = true;
                    error = Some("HTTP 403: access denied (5 min cooldown)".to_string());
                } else if resp.status != 200 {
                    error = Some(format!("http {}", resp.status));
                } else {
                    let text = resp.text;
                    let chars = text.chars().count();
                    if text.is_empty()
                        || chars < MIN_HTML_LEN
                        || text.to_lowercase().contains("just a moment")
                    {
                        error = Some("cloudflare challenge".to_string());
                    } else {
                        html = Some(text);
                        error = None;
                    }
                }
            }
            Err(exc) => {
                error = Some(format!("request error ({exc})"));
            }
        }

        {
            let mut retry = self.retry_at.lock();
            if denied {
                retry.insert(
                    entry,
                    RetryState::CoolDown(
                        Instant::now() + Duration::from_secs(DENIED_COOLDOWN_SECS),
                    ),
                );
            } else if probing && matches!(retry.get(&entry), Some(RetryState::Probe)) {
                retry.remove(&entry);
            }
            let should_update = denied || !retry.contains_key(&entry);
            if should_update {
                if let Some(err) = error {
                    source_fail(&source, err);
                } else {
                    source_ok(&source);
                }
            }
        }
        html
    }

    async fn search_work_url(&self, av_id: &str) -> Option<String> {
        let html = self
            .fetch(
                &format!("{MISSAV_BASE_URL}/search/{}", quote_segment(av_id)),
                Entry::WorkSearch,
            )
            .await?;
        let doc = Html::parse_document(&html);
        let prefix = format!("{MISSAV_BASE_URL}/");
        let norm = av_id.to_uppercase().replace('-', "");
        let a_sel = selector("a");
        for a in doc.select(&a_sel) {
            let Some(href) = a.attr("href") else { continue };
            if !href.starts_with(&prefix) {
                continue;
            }
            let text = text_spaced(&a);
            if !norm.is_empty() && text.to_uppercase().replace('-', "").contains(&norm) {
                return Some(href.to_string());
            }
        }
        None
    }

    fn parse_detail(html: &str, av_id: &str, url: &str) -> Option<MissavWork> {
        let doc = Html::parse_document(html);
        let title = doc
            .select(&selector("h1"))
            .next()
            .map(|h1| text_no_sep(&h1))
            .unwrap_or_default();
        if title.is_empty() {
            return None;
        }
        let img = doc
            .select(&selector("meta[property=\"og:image\"]"))
            .next()
            .and_then(|m| m.attr("content"))
            .unwrap_or("")
            .to_string();
        let mut magnets: Vec<MagnetLink> = Vec::new();
        let magnet_sel = selector("a[href^=\"magnet:\"]");
        for m in doc.select(&magnet_sel) {
            let link = m.attr("href").unwrap_or("").trim();
            if !link.is_empty() {
                magnets.push(MagnetLink {
                    title: String::new(),
                    magnet: link.to_string(),
                    size: String::new(),
                    source: "missav".to_string(),
                    tags: Vec::new(),
                    seeders: 0,
                });
            }
        }
        let mut stars: Vec<String> = Vec::new();
        if let Some((_, star_part)) = title.split_once(" - ") {
            let star = star_part.trim();
            if !star.is_empty() && star.to_uppercase() != av_id.to_uppercase() {
                stars.push(star.to_string());
            }
        }
        let full_text = doc_text_spaced(&doc);
        let date = DATE_RE
            .find(&full_text)
            .map(|m| m.as_str().to_string())
            .unwrap_or_else(|| "未知".to_string());
        Some(MissavWork {
            id: av_id.to_string(),
            title,
            date,
            img,
            url: url.to_string(),
            stars,
            magnets,
        })
    }

    pub async fn get_work_detail(&self, av_id: &str) -> Option<MissavWork> {
        let av_id = av_id.trim();
        if av_id.is_empty() {
            return None;
        }
        if let Some(cached) = self.cache.get_as::<_, MissavWork>(&av_id) {
            return Some(cached);
        }
        let href = self.search_work_url(av_id).await?;
        let html = self.fetch(&href, Entry::WorkDetail).await?;
        let work = Self::parse_detail(&html, av_id, &href)?;
        if let Ok(value) = serde_json::to_value(&work) {
            self.cache.set(&av_id, value, None, true);
        }
        Some(work)
    }

    pub async fn get_top_actresses(&self, limit: usize) -> Vec<ActorSearchResult> {
        let limit = limit.clamp(1, 100);
        let Some(html) = self
            .fetch(
                &format!("{MISSAV_BASE_URL}/actresses/ranking"),
                Entry::Ranking,
            )
            .await
        else {
            return Vec::new();
        };
        let doc = Html::parse_document(&html);
        let a_sel = selector("a[href*=\"/actresses/\"]");
        let mut seen: HashSet<String> = HashSet::new();
        let mut result: Vec<ActorSearchResult> = Vec::new();
        for a in doc.select(&a_sel) {
            let href = a.attr("href").unwrap_or("");
            if href.contains("/actresses/ranking")
                || !href.split('?').next().unwrap_or("").contains("actresses/")
            {
                continue;
            }
            let Some(caps) = RANKING_ACTOR_RE.captures(href) else {
                continue;
            };
            let raw = &caps[1];
            let decoded = percent_encoding::percent_decode_str(raw)
                .decode_utf8_lossy()
                .to_string();
            let name = decoded.trim().to_string();
            if name.is_empty() || !seen.insert(name.clone()) {
                continue;
            }
            result.push(ActorSearchResult {
                name,
                url: href.to_string(),
                avatar: String::new(),
            });
            if result.len() >= limit {
                break;
            }
        }
        result
    }

    pub async fn search_actress(&self, name: &str) -> Option<String> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let name_trad = translate_jp_to_trad(name);
        let name_norm = self.norm(name);
        let html = self
            .fetch(
                &format!("{MISSAV_BASE_URL}/search/{}", quote_segment(name)),
                Entry::ActressSearch,
            )
            .await?;
        let doc = Html::parse_document(&html);
        let a_sel = selector("a");
        for a in doc.select(&a_sel) {
            let text = text_spaced(&a);
            if text.is_empty() || text.chars().count() > 120 {
                continue;
            }
            let matched = text.contains(&name_trad) || self.norm(&text).contains(&name_norm);
            if !matched {
                continue;
            }
            if let Some((_, star)) = text.split_once(" - ") {
                let star = star.trim();
                if !star.is_empty() {
                    return Some(star.to_string());
                }
            }
            if let Some(caps) = BLOCK_RE.captures(&text) {
                let star = caps[1].trim();
                if !star.is_empty() {
                    return Some(star.to_string());
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_service(html_map: HashMap<String, Option<String>>) -> MissavService {
        let cache = Arc::new(TtlCache::new(64, 3600, None, None));
        let client = Arc::new(HttpClient::new("", Duration::from_secs(1)).unwrap());
        let svc = MissavService::new(cache, client);
        // Tests call parsing helpers directly via a small wrapper below; network
        // fetch cannot be mocked on the concrete client, so this helper is unused.
        let _ = (svc, html_map);
        MissavService::new(
            Arc::new(TtlCache::new(64, 3600, None, None)),
            Arc::new(HttpClient::new("", Duration::from_secs(1)).unwrap()),
        )
    }

    #[test]
    fn parse_detail_fields() {
        let html = r#"<html><head>
<meta property="og:image" content="https://fourhoi.com/abf-374/cover-n.jpg">
</head><body>
<h1>ABF-374 愛麗絲無雙釋愛麗絲 - 釋アリス</h1>
<div class="video-info">發行日期：2026-07-30</div>
<a href="magnet:?xt=urn:btih:AAA&dn=ABF-374">m1</a>
<a href="magnet:?xt=urn:btih:BBB&dn=ABF-374-U">m2</a>
<a href="https://missav.ai">home</a>
</body></html>"#;
        let work =
            MissavService::parse_detail(html, "ABF-374", "https://missav.ai/abf-374").unwrap();
        assert_eq!(work.id, "ABF-374");
        assert!(work.title.contains("愛麗絲"));
        assert_eq!(work.date, "2026-07-30");
        assert_eq!(work.img, "https://fourhoi.com/abf-374/cover-n.jpg");
        assert_eq!(work.stars, vec!["釋アリス".to_string()]);
        assert_eq!(work.magnets.len(), 2);
    }

    #[test]
    fn jp_mappings_translate() {
        assert_eq!(translate_jp_to_trad("竜宮姫"), "龍宮姬");
        assert_eq!(translate_jp_to_cn("亞"), "亚");
    }

    #[tokio::test]
    async fn actress_search_parsing_via_fetch_unavailable_is_none() {
        let svc = make_service(HashMap::new());
        // No network in unit tests; empty/invalid input short-circuits.
        assert!(svc.search_actress("").await.is_none());
    }
}
