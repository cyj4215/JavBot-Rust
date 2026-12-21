use crate::cache::TtlCache;
use crate::health::{source_fail, source_ok};
use crate::models::{ActorSearchResult, JavDbWork, MagnetLink};
use crate::services::html_util::{selector, text_no_sep, text_spaced};
use crate::services::http::HttpClient;
use crate::services::magnet::{extract_size, magnet_key};
use parking_lot::Mutex;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use scraper::{ElementRef, Html};
use serde_json::Value;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

pub const JAVDB_BASE_URL: &str = "https://javdb.com";
const CURL_TIMEOUT_SECS: u64 = 25;
const MAGNET_COOLDOWN_SECS: u64 = 300;
pub const MAGNET_CACHE_TTL: i64 = 21600;
pub const NEGATIVE_CACHE_TTL: i64 = 300;
const REQUEST_SPACING_SECS: f64 = 2.0;

const QUOTE_SAFE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'_')
    .remove(b'.')
    .remove(b'-')
    .remove(b'~')
    .remove(b'/');

fn quote_query(s: &str) -> String {
    utf8_percent_encode(s, QUOTE_SAFE).to_string()
}

const CHROME_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const CURL_HEADERS: &[(&str, &str)] = &[
    ("User-Agent", CHROME_UA),
    (
        "Accept",
        "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
    ),
    ("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8"),
    ("Referer", "https://www.google.com/"),
    ("DNT", "1"),
];

static DATE_IN_META_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d{4}-\d{2}-\d{2})").unwrap());
static WORK_COUNT_PATTERNS: LazyLock<[Regex; 2]> = LazyLock::new(|| {
    [
        Regex::new(r"共\s*([0-9,]+)\s*部").unwrap(),
        Regex::new(r"共\s*([0-9,]+)\s*个").unwrap(),
    ]
});

fn is_cloudflare_challenge(html: &str) -> bool {
    let lowered = html.to_lowercase();
    [
        "just a moment",
        "cf-browser-verification",
        "attention required",
    ]
    .iter()
    .any(|marker| lowered.contains(marker))
}

fn normalize_code(code: &str) -> String {
    code.trim().to_uppercase().replace(['-', '_'], "")
}

async fn fetch_url(http: &HttpClient, url: &str) -> Option<String> {
    match http
        .get_raw(
            url,
            CURL_HEADERS,
            Some(Duration::from_secs(CURL_TIMEOUT_SECS)),
        )
        .await
    {
        Ok(resp) => {
            source_ok("javdb");
            Some(resp.text)
        }
        Err(e) => {
            tracing::warn!("javdb HTTP primary failed: {e}, falling back to curl");
            let result = http.curl_get(url, CURL_TIMEOUT_SECS, CURL_HEADERS).await;
            if result.is_none() {
                source_fail("javdb", "fetch failed");
            } else {
                source_ok("javdb");
            }
            result
        }
    }
}

pub fn parse_actor_search(html: &str) -> Vec<ActorSearchResult> {
    let doc = Html::parse_document(html);
    if let Some(title) = doc.select(&selector("title")).next() {
        let lowered = text_no_sep(&title).to_lowercase();
        if lowered.contains("cloudflare") || lowered.contains("challenge") {
            tracing::warn!("JavDb returned Cloudflare challenge page");
            return Vec::new();
        }
    }
    let mut actors: Vec<ActorSearchResult> = Vec::new();
    for box_el in doc.select(&selector(".actor-box")) {
        let Some(a_tag) = box_el.select(&selector("a")).next() else {
            continue;
        };
        let mut name = a_tag
            .select(&selector("strong"))
            .next()
            .map(|s| text_no_sep(&s))
            .unwrap_or_default();
        if name.is_empty() {
            name = a_tag.attr("title").unwrap_or("").trim().to_string();
        }
        let href = a_tag.attr("href").unwrap_or("");
        let actor_url = if !href.is_empty() && !href.starts_with("http") {
            format!("{JAVDB_BASE_URL}{href}")
        } else {
            href.to_string()
        };
        let mut img = String::new();
        if let Some(img_tag) = box_el.select(&selector("img")).next() {
            img = img_tag.attr("src").unwrap_or("").to_string();
            if img.is_empty() {
                img = img_tag.attr("data-src").unwrap_or("").to_string();
            }
            if !img.is_empty() && !img.starts_with("http") {
                img = format!("{JAVDB_BASE_URL}{img}");
            }
        }
        if !name.is_empty() {
            actors.push(ActorSearchResult {
                name,
                url: actor_url,
                avatar: img,
            });
        }
    }
    actors
}

pub fn parse_movie_list(html: &str, limit: usize) -> Vec<JavDbWork> {
    let doc = Html::parse_document(html);
    if let Some(title) = doc.select(&selector("title")).next() {
        let lowered = text_no_sep(&title).to_lowercase();
        if lowered.contains("cloudflare") || lowered.contains("challenge") {
            tracing::warn!("JavDb returned Cloudflare challenge page");
            return Vec::new();
        }
    }
    let items: Vec<ElementRef> = {
        let box_sel = selector("a.box");
        if let Some(list) = doc.select(&selector(".movie-list")).next() {
            list.select(&box_sel).take(limit).collect()
        } else {
            doc.select(&box_sel).take(limit).collect()
        }
    };
    let mut works: Vec<JavDbWork> = Vec::new();
    for item in items {
        let mut av_id = item
            .select(&selector("strong"))
            .next()
            .map(|s| text_no_sep(&s).trim().to_string())
            .unwrap_or_default();
        if av_id.is_empty() {
            av_id = item
                .select(&selector(".uid"))
                .next()
                .map(|s| text_no_sep(&s).trim().to_string())
                .unwrap_or_default();
        }
        let title = match item.select(&selector(".video-title")).next() {
            Some(el) => {
                let text = text_no_sep(&el);
                text.replace(&av_id, "").trim().to_string()
            }
            None => String::new(),
        };
        let mut date = String::new();
        if let Some(meta) = item.select(&selector(".meta")).next() {
            let meta_text: String = meta.text().collect();
            if let Some(caps) = DATE_IN_META_RE.captures(&meta_text) {
                date = caps[1].to_string();
            }
        }
        let mut img = String::new();
        if let Some(img_tag) = item.select(&selector("img")).next() {
            img = img_tag.attr("src").unwrap_or("").to_string();
            if img.is_empty() {
                img = img_tag.attr("data-src").unwrap_or("").to_string();
            }
        }
        let href = item.attr("href").unwrap_or("");
        let url = if !href.is_empty() && !href.starts_with("http") {
            format!("{JAVDB_BASE_URL}{href}")
        } else {
            href.to_string()
        };
        if !av_id.is_empty() {
            works.push(JavDbWork {
                id: av_id,
                title,
                date: if date.is_empty() {
                    "未知".to_string()
                } else {
                    date
                },
                img,
                url,
            });
        }
    }
    works
}

pub fn parse_actor_work_count(html: &str) -> Option<i64> {
    if html.is_empty() {
        return None;
    }
    for pat in WORK_COUNT_PATTERNS.iter() {
        if let Some(caps) = pat.captures(html) {
            let raw = caps[1].replace(',', "");
            return raw.parse::<i64>().ok();
        }
    }
    None
}

fn find_row(el: ElementRef<'_>) -> Option<ElementRef<'_>> {
    let parent = el.parent();
    let mut cur = parent;
    while let Some(node) = cur {
        if let Some(el2) = ElementRef::wrap(node) {
            let name = el2.value().name();
            if name == "tr" || name == "li" || name == "div" {
                return Some(el2);
            }
        }
        cur = node.parent();
    }
    parent.and_then(ElementRef::wrap)
}

pub fn parse_magnets(html: &str) -> Vec<MagnetLink> {
    let doc = Html::parse_document(html);
    let container = doc.select(&selector("#magnets-content")).next();
    let button_sel = selector("button[data-clipboard-text]");
    let anchor_sel = selector("a[href^=\"magnet:\"]");
    let raw: Vec<(String, String)> = {
        let mut items: Vec<(String, String)> = Vec::new();
        let mut collect = |button: ElementRef, anchor: ElementRef| {
            let _ = (button, anchor);
        };
        let _ = &mut collect;
        if let Some(container) = container {
            for button in container.select(&button_sel) {
                let link = button.attr("data-clipboard-text").unwrap_or("").trim();
                if link.starts_with("magnet:") {
                    let text = find_row(button)
                        .map(|r| text_spaced(&r))
                        .unwrap_or_default();
                    items.push((link.to_string(), text));
                }
            }
            for anchor in container.select(&anchor_sel) {
                let link = anchor.attr("href").unwrap_or("").trim();
                if link.starts_with("magnet:") {
                    let text = find_row(anchor)
                        .map(|r| text_spaced(&r))
                        .unwrap_or_default();
                    items.push((link.to_string(), text));
                }
            }
        } else {
            for button in doc.select(&button_sel) {
                let link = button.attr("data-clipboard-text").unwrap_or("").trim();
                if link.starts_with("magnet:") {
                    let text = find_row(button)
                        .map(|r| text_spaced(&r))
                        .unwrap_or_default();
                    items.push((link.to_string(), text));
                }
            }
            for anchor in doc.select(&anchor_sel) {
                let link = anchor.attr("href").unwrap_or("").trim();
                if link.starts_with("magnet:") {
                    let text = find_row(anchor)
                        .map(|r| text_spaced(&r))
                        .unwrap_or_default();
                    items.push((link.to_string(), text));
                }
            }
        }
        items
    };

    let mut magnets: Vec<MagnetLink> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (link, text) in raw {
        let mut tags: Vec<String> = Vec::new();
        if text.contains("中字") || text.contains("字幕") {
            tags.push("中字".to_string());
        }
        if text.to_uppercase().contains("HD") || text.contains("高清") {
            tags.push("HD".to_string());
        }
        let item = MagnetLink {
            title: String::new(),
            magnet: link,
            size: extract_size(&text),
            source: "javdb".to_string(),
            tags,
            seeders: 0,
        };
        let key = magnet_key(&item);
        if !seen.insert(key) {
            continue;
        }
        magnets.push(item);
    }
    magnets
}

/// High-level JavDb scraping with caching.
pub struct JavDbScraper {
    cache: Arc<TtlCache>,
    http: Arc<HttpClient>,
    last_request: Mutex<Option<Instant>>,
    request_lock: tokio::sync::Mutex<()>,
    magnet_retry_at: Mutex<Option<Instant>>,
}

impl JavDbScraper {
    pub fn new(cache: Arc<TtlCache>, http: Arc<HttpClient>) -> Self {
        Self {
            cache,
            http,
            last_request: Mutex::new(None),
            request_lock: tokio::sync::Mutex::new(()),
            magnet_retry_at: Mutex::new(None),
        }
    }

    async fn rate_limited_fetch(&self, url: &str) -> Option<String> {
        let _guard = self.request_lock.lock().await;
        let wait = {
            let last = *self.last_request.lock();
            match last {
                Some(last) => {
                    let target = last + Duration::from_secs_f64(REQUEST_SPACING_SECS);
                    let now = Instant::now();
                    target.saturating_duration_since(now)
                }
                None => Duration::ZERO,
            }
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        *self.last_request.lock() = Some(Instant::now());
        fetch_url(&self.http, url).await
    }

    fn in_magnet_cooldown(&self) -> bool {
        match *self.magnet_retry_at.lock() {
            Some(until) => Instant::now() < until,
            None => false,
        }
    }

    fn start_magnet_cooldown(&self) {
        *self.magnet_retry_at.lock() =
            Some(Instant::now() + Duration::from_secs(MAGNET_COOLDOWN_SECS));
    }

    pub async fn search_actress(&self, name: &str) -> Option<ActorSearchResult> {
        let cache_key = ("javdb_search", name.trim().to_lowercase());
        if let Some(cached) = self.cache.get_as::<_, ActorSearchResult>(&cache_key) {
            return Some(cached);
        }
        let url = format!("{JAVDB_BASE_URL}/search?q={}&f=actor", quote_query(name));
        let html = self.rate_limited_fetch(&url).await?;
        let actors = parse_actor_search(&html);
        let result = actors.into_iter().next()?;
        if let Ok(value) = serde_json::to_value(&result) {
            self.cache.set(&cache_key, value, None, true);
        }
        Some(result)
    }

    pub async fn get_actor_works(&self, actor_url: &str, limit: usize) -> Vec<JavDbWork> {
        let cache_key = ("javdb_works", actor_url, limit);
        if let Some(cached) = self.cache.get_as::<_, Vec<JavDbWork>>(&cache_key) {
            return cached;
        }
        let Some(html) = self.rate_limited_fetch(actor_url).await else {
            return Vec::new();
        };
        let works = parse_movie_list(&html, limit);
        if !works.is_empty()
            && let Ok(value) = serde_json::to_value(&works)
        {
            self.cache.set(&cache_key, value, None, true);
        }
        if let Some(count) = parse_actor_work_count(&html) {
            self.cache
                .set(&("javdb_count", actor_url), Value::from(count), None, true);
        }
        works
    }

    pub async fn get_actor_work_count(&self, actor_url: &str) -> Option<i64> {
        let cached = self.cache.get(&("javdb_count", actor_url))?;
        cached.as_i64()
    }

    pub async fn get_actress_works(&self, name: &str, limit: usize) -> Vec<JavDbWork> {
        let Some(actor) = self.search_actress(name).await else {
            return Vec::new();
        };
        self.get_actor_works(&actor.url, limit).await
    }

    pub async fn get_actors_ranking(&self, limit: usize, page: i64) -> Vec<ActorSearchResult> {
        let cache_key = ("javdb_actors", page);
        if let Some(cached) = self.cache.get_as::<_, Vec<ActorSearchResult>>(&cache_key) {
            return cached;
        }
        let url = format!("{JAVDB_BASE_URL}/actors?page={page}");
        let Some(html) = self.rate_limited_fetch(&url).await else {
            return Vec::new();
        };
        let actors = parse_actor_search(&html);
        if !actors.is_empty()
            && let Ok(value) = serde_json::to_value(&actors)
        {
            self.cache.set(&cache_key, value, None, true);
        }
        actors.into_iter().take(limit).collect()
    }

    async fn find_magnet_detail_url(&self, code: &str) -> Option<String> {
        let cache_key = ("javdb_code_url", code.to_string());
        if let Some(cached) = self.cache.get(&cache_key) {
            if let Some(s) = cached.as_str() {
                return if s.is_empty() {
                    None
                } else {
                    Some(s.to_string())
                };
            }
            return None;
        }
        if self.in_magnet_cooldown() {
            return None;
        }
        let url = format!("{JAVDB_BASE_URL}/search?q={}&f=all", quote_query(code));
        let html = self.rate_limited_fetch(&url).await;
        let html = match html {
            Some(h) if !h.is_empty() && !is_cloudflare_challenge(&h) => h,
            _ => {
                self.start_magnet_cooldown();
                source_fail("javdb.magnet", "cloudflare challenge on search");
                return None;
            }
        };
        let mut target_url = String::new();
        for work in parse_movie_list(&html, 20) {
            if normalize_code(&work.id) == code {
                target_url = work.url;
                break;
            }
        }
        let ttl = if target_url.is_empty() {
            NEGATIVE_CACHE_TTL
        } else {
            MAGNET_CACHE_TTL
        };
        self.cache.set(
            &cache_key,
            Value::String(target_url.clone()),
            Some(ttl),
            true,
        );
        if target_url.is_empty() {
            None
        } else {
            Some(target_url)
        }
    }

    pub async fn get_magnets(&self, av_id: &str, limit: usize) -> Vec<MagnetLink> {
        let code = normalize_code(av_id);
        if code.is_empty() {
            return Vec::new();
        }
        let cache_key = ("javdb_magnets", code.clone());
        if let Some(cached) = self.cache.get_as::<_, Vec<MagnetLink>>(&cache_key) {
            return cached.into_iter().take(limit).collect();
        }
        if self.in_magnet_cooldown() {
            return Vec::new();
        }
        let Some(detail_url) = self.find_magnet_detail_url(&code).await else {
            return Vec::new();
        };
        let html = self.rate_limited_fetch(&detail_url).await;
        let html = match html {
            Some(h) if !h.is_empty() && !is_cloudflare_challenge(&h) => h,
            _ => {
                self.start_magnet_cooldown();
                source_fail("javdb.magnet", "cloudflare challenge on detail");
                return Vec::new();
            }
        };
        let magnets = parse_magnets(&html);
        source_ok("javdb.magnet");
        let ttl = if magnets.is_empty() {
            NEGATIVE_CACHE_TTL
        } else {
            MAGNET_CACHE_TTL
        };
        if let Ok(value) = serde_json::to_value(&magnets) {
            self.cache.set(&cache_key, value, Some(ttl), true);
        }
        magnets.into_iter().take(limit).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_actor_avatar_urls() {
        let html = r#"<div class="actor-box">
            <a href="/actors/abc"><strong>三上悠亜</strong></a>
            <img class="avatar" src="/uploads/actor/avatar/yyy.jpg">
        </div>"#;
        let actors = parse_actor_search(html);
        assert_eq!(actors.len(), 1);
        assert_eq!(
            actors[0].avatar,
            "https://javdb.com/uploads/actor/avatar/yyy.jpg"
        );
        assert_eq!(actors[0].url, "https://javdb.com/actors/abc");
    }

    #[test]
    fn parse_actor_work_count_works() {
        assert_eq!(parse_actor_work_count("共 1,234 部"), Some(1234));
        assert_eq!(parse_actor_work_count("共 56 个"), Some(56));
        assert_eq!(parse_actor_work_count("nothing"), None);
    }

    #[test]
    fn parse_magnets_tags_and_dedup() {
        let html = r#"<div id="magnets-content">
          <div class="item"><button data-clipboard-text="magnet:?xt=urn:btih:AAA">x</button>
            <span>1.2 GB 中字 HD</span></div>
          <a href="magnet:?xt=urn:btih:aaa&tr=two">dup</a>
          <div class="item"><button data-clipboard-text="magnet:?xt=urn:btih:BBB">x</button>
            <span>800 MB</span></div>
        </div>"#;
        let magnets = parse_magnets(html);
        assert_eq!(magnets.len(), 2);
        assert_eq!(magnets[0].size, "1.2 GB");
        assert!(magnets[0].tags.contains(&"中字".to_string()));
        assert!(magnets[0].tags.contains(&"HD".to_string()));
    }

    #[test]
    fn parse_movie_list_works() {
        let html = r#"<div class="movie-list">
          <a class="box" href="/v/abc"><strong>SSIS-123</strong>
            <div class="video-title">SSIS-123 Title</div>
            <div class="meta">2026-05-10</div>
          </a></div>"#;
        let works = parse_movie_list(html, 10);
        assert_eq!(works.len(), 1);
        assert_eq!(works[0].id, "SSIS-123");
        assert_eq!(works[0].title, "Title");
        assert_eq!(works[0].url, "https://javdb.com/v/abc");
    }
}
