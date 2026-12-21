use crate::cache::TtlCache;
use crate::health::{source_fail, source_ok};
use crate::models::{JavBusWork, MagnetLink, StarInfo};
use crate::rate_limiter::RateLimiter;
use crate::services::html_util::{selector, text_no_sep, text_spaced};
use crate::services::http::HttpClient;
use crate::services::magnet::{MagnetSearch, merge_magnets};
use crate::services::sources::missav::MissavService;
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use scraper::{ElementRef, Html};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const JAVBUS_BASE_URL: &str = "https://www.javbus.com";
const JAVBUS_TIMEOUT_SECS: u64 = 10;

const PATH_SAFE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'_')
    .remove(b'.')
    .remove(b'-')
    .remove(b'~');

fn encode_segment(s: &str) -> String {
    utf8_percent_encode(s, PATH_SAFE).to_string()
}

const JAVBUS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Safari/605.1.15";

static UC_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"var\s+uc\s*=\s*([^;]+);").unwrap());
static GID_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"var\s+gid\s*=\s*([^;]+);").unwrap());

fn strip_js_value(raw: &str) -> String {
    raw.trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim()
        .to_string()
}

fn normalize_img(src: &str) -> String {
    let s = src.trim();
    if s.is_empty() {
        return String::new();
    }
    if s.starts_with("http") {
        s.to_string()
    } else if s.starts_with("//") {
        format!("https:{s}")
    } else {
        format!("{JAVBUS_BASE_URL}/{s}")
    }
}

#[derive(Clone)]
pub struct JavBusClient {
    http: Arc<HttpClient>,
    av_meta_cache: Arc<TtlCache>,
    limiter: Arc<RateLimiter>,
    uncensored: bool,
    missav: Option<Arc<MissavService>>,
    magnet_search: Option<Arc<MagnetSearch>>,
    javbus_timeout: f64,
}

impl JavBusClient {
    pub fn new(
        http: Arc<HttpClient>,
        av_meta_cache: Arc<TtlCache>,
        limiter: Arc<RateLimiter>,
        uncensored: bool,
        missav: Option<Arc<MissavService>>,
        magnet_search: Option<Arc<MagnetSearch>>,
    ) -> Self {
        Self {
            http,
            av_meta_cache,
            limiter,
            uncensored,
            missav,
            magnet_search,
            javbus_timeout: 20.0,
        }
    }

    pub fn with_timeout(mut self, javbus_timeout: f64) -> Self {
        self.javbus_timeout = javbus_timeout.max(0.05);
        self
    }

    async fn rate_wait(&self) {
        self.limiter.async_wait().await;
    }

    async fn send_get(
        &self,
        url: &str,
        referer: Option<&str>,
        load_limited: bool,
    ) -> (i64, Option<String>) {
        if load_limited {
            self.rate_wait().await;
        }
        let mut headers: Vec<(&str, &str)> = vec![
            (
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            ),
            ("Accept-Language", "zh-CN,zh-Hans;q=0.9"),
            ("User-Agent", JAVBUS_UA),
        ];
        if let Some(referer) = referer {
            headers.push(("Referer", referer));
        }
        match self
            .http
            .get_raw(
                url,
                &headers,
                Some(Duration::from_secs(JAVBUS_TIMEOUT_SECS)),
            )
            .await
        {
            Ok(resp) => {
                if resp.status == 200 {
                    (200, Some(resp.text))
                } else {
                    (404, None)
                }
            }
            Err(err) => {
                tracing::debug!("JavBus 请求失败: {url}: {err}");
                (502, None)
            }
        }
    }

    pub async fn get_av_meta(&self, av_id: &str, is_uncensored: bool) -> JavBusWork {
        let cache_key = (av_id, is_uncensored);
        if let Some(cached) = self.av_meta_cache.get_as::<_, JavBusWork>(&cache_key) {
            return cached;
        }

        let mut work = JavBusWork {
            id: av_id.to_string(),
            date: "未知".to_string(),
            ..Default::default()
        };
        let lower = av_id.to_lowercase();
        let url = format!("{JAVBUS_BASE_URL}/{lower}");
        let (code, body) = self.send_get(&url, None, true).await;
        if code != 200 {
            source_fail("javbus", format!("http {code}"));
            return self.fallback_to_missav(av_id, is_uncensored).await;
        }
        let Some(html) = body else {
            source_fail("javbus", format!("http {code}"));
            return self.fallback_to_missav(av_id, is_uncensored).await;
        };
        source_ok("javbus");

        let (uc, gid) = {
            let doc = Html::parse_document(&html);
            if let Some(big) = doc.select(&selector(".bigImage")).next() {
                let href = big.attr("href").unwrap_or("");
                let title_attr = big
                    .select(&selector("img"))
                    .next()
                    .and_then(|img| img.attr("title"))
                    .unwrap_or("");
                if !title_attr.trim().is_empty() {
                    work.title = title_attr.trim().to_string();
                }
                let img = normalize_img(href);
                if img.starts_with("http") {
                    work.img = img;
                }
            }

            let paras: Vec<ElementRef> = {
                let list: Vec<ElementRef> = doc.select(&selector("div.col-md-3.info p")).collect();
                if list.is_empty() {
                    doc.select(&selector("div.info p")).collect()
                } else {
                    list
                }
            };
            for (i, p) in paras.iter().enumerate() {
                let raw_text: String = p.text().collect();
                if raw_text.contains("識別碼:") {
                    continue;
                } else if raw_text.contains("發行日期:") {
                    let after = raw_text
                        .split_once("發行日期:")
                        .map(|(_, rest)| rest)
                        .unwrap_or("");
                    let date: String = after
                        .chars()
                        .filter(|c| !c.is_whitespace() && *c != '"')
                        .collect();
                    if !date.is_empty() {
                        work.date = date;
                    }
                } else if raw_text.contains("類別:") {
                    if let Some(next) = paras.get(i + 1) {
                        let mut tags: Vec<String> = Vec::new();
                        for a in next.select(&selector("a")) {
                            let t: String = a
                                .text()
                                .collect::<String>()
                                .split_whitespace()
                                .collect::<String>();
                            if !t.is_empty() && !tags.contains(&t) {
                                tags.push(t);
                            }
                        }
                        if !tags.is_empty() {
                            work.tags = tags;
                        }
                    }
                } else if i == paras.len().saturating_sub(1) {
                    for a in p.select(&selector("a")) {
                        let name: String = a
                            .text()
                            .collect::<String>()
                            .split_whitespace()
                            .collect::<String>();
                        if !name.is_empty() && !work.stars.contains(&name) {
                            work.stars.push(name);
                        }
                    }
                }
            }

            let uc = UC_RE
                .captures(&html)
                .map(|c| strip_js_value(&c[1]))
                .unwrap_or_default();
            let gid = GID_RE
                .captures(&html)
                .map(|c| strip_js_value(&c[1]))
                .unwrap_or_default();
            (uc, gid)
        };
        if !uc.is_empty() || !gid.is_empty() {
            let ajax_url =
                format!("{JAVBUS_BASE_URL}/ajax/uncledatoolsbyajax.php?lang=zh&gid={gid}&uc={uc}");
            let referer = format!("{JAVBUS_BASE_URL}/{lower}");
            let (acode, abody) = self.send_get(&ajax_url, Some(&referer), false).await;
            if acode == 200
                && let Some(ahtml) = abody
            {
                let mut magnets = parse_javbus_magnets(&ahtml);
                if is_uncensored {
                    magnets = filter_nice_magnets(magnets, "无码");
                }
                magnets.truncate(5);
                work.magnets = magnets;
            }
        }
        work.url = url;
        if (!work.title.is_empty() || !work.img.is_empty())
            && let Ok(value) = serde_json::to_value(&work)
        {
            self.av_meta_cache.set(&cache_key, value, None, true);
        }
        work
    }

    async fn fallback_to_missav(&self, av_id: &str, is_uncensored: bool) -> JavBusWork {
        let Some(missav) = &self.missav else {
            return JavBusWork {
                id: av_id.to_string(),
                date: "未知".to_string(),
                ..Default::default()
            };
        };
        let work = match missav.get_work_detail(av_id).await {
            Some(work) => work,
            None => {
                return JavBusWork {
                    id: av_id.to_string(),
                    date: "未知".to_string(),
                    ..Default::default()
                };
            }
        };
        let result = JavBusWork {
            id: av_id.to_string(),
            title: work.title,
            title_cn: String::new(),
            date: if work.date.is_empty() {
                "未知".to_string()
            } else {
                work.date
            },
            duration: String::new(),
            score: String::new(),
            tags: Vec::new(),
            img: if work.img.starts_with("http") {
                work.img
            } else {
                String::new()
            },
            url: work.url,
            magnets: work.magnets.into_iter().take(3).collect(),
            stars: work.stars,
        };
        if let Ok(value) = serde_json::to_value(&result) {
            self.av_meta_cache
                .set(&(av_id, is_uncensored), value, None, true);
        }
        result
    }

    pub async fn get_av_series(&self, av_id: &str) -> Option<(String, String)> {
        let cache_key = ("series", av_id);
        if let Some(cached) = self.av_meta_cache.get(&cache_key)
            && let Some(obj) = cached.as_object()
        {
            if obj.get("found").and_then(Value::as_bool) == Some(true) {
                let name = obj
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let id = obj
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                return Some((name, id));
            }
            if obj.get("checked").and_then(Value::as_bool) == Some(true) {
                return None;
            }
        }
        let url = format!("{JAVBUS_BASE_URL}/{}", av_id.to_lowercase());
        let (code, body) = self.send_get(&url, None, true).await;
        if code != 200 {
            return None;
        }
        let html = body?;
        let doc = Html::parse_document(&html);
        let mut result: Option<(String, String)> = None;
        if let Some(link) = doc.select(&selector("a[href*=\"/series/\"]")).next() {
            let name = text_spaced(&link).trim().to_string();
            let href = link.attr("href").unwrap_or("").trim_end_matches('/');
            let sid = href.rsplit('/').next().unwrap_or("").to_string();
            if !name.is_empty() && !sid.is_empty() {
                result = Some((name, sid));
            }
        }
        let value = match &result {
            Some((name, id)) => json!({"found": true, "name": name, "id": id}),
            None => json!({"found": false, "checked": true}),
        };
        self.av_meta_cache.set(&cache_key, value, None, true);
        result
    }

    pub async fn get_ids_from_page(&self, base_page_url: &str, page: i64) -> (i64, Vec<String>) {
        self.rate_wait().await;
        let url = if page != -1 {
            format!("{base_page_url}/{page}")
        } else {
            let (code, body) = self.send_get_unguarded(base_page_url).await;
            if code != 200 {
                return (code, Vec::new());
            }
            let html = body.unwrap_or_default();
            let doc = Html::parse_document(&html);
            let lis: Vec<ElementRef> = doc
                .select(&selector(".pagination.pagination-lg li"))
                .collect();
            let max_page = if lis.len() >= 2 {
                text_no_sep(&lis[lis.len() - 2])
                    .trim()
                    .parse::<i64>()
                    .unwrap_or(1)
                    .max(1)
            } else {
                1
            };
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as i64)
                .unwrap_or(0);
            let chosen = (nanos % max_page) + 1;
            format!("{base_page_url}/{chosen}")
        };
        let (code, body) = self.send_get_unguarded(&url).await;
        if code != 200 {
            return (code, Vec::new());
        }
        let html = body.unwrap_or_default();
        let doc = Html::parse_document(&html);
        let mut ids: Vec<String> = Vec::new();
        for tag in doc.select(&selector(".movie-box")) {
            let href = tag.attr("href").unwrap_or("");
            if let Some(id) = href.rsplit('/').next()
                && !id.is_empty()
            {
                ids.push(id.to_string());
            }
        }
        if ids.is_empty() {
            return (404, Vec::new());
        }
        (200, ids)
    }

    async fn send_get_unguarded(&self, url: &str) -> (i64, Option<String>) {
        // Same request as send_get but without touching the rate limiter.
        let headers: Vec<(&str, &str)> = vec![
            (
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            ),
            ("Accept-Language", "zh-CN,zh-Hans;q=0.9"),
            ("User-Agent", JAVBUS_UA),
        ];
        match self
            .http
            .get_raw(
                url,
                &headers,
                Some(Duration::from_secs(JAVBUS_TIMEOUT_SECS)),
            )
            .await
        {
            Ok(resp) => {
                if resp.status == 200 {
                    (200, Some(resp.text))
                } else {
                    (404, None)
                }
            }
            Err(_) => (502, None),
        }
    }

    pub async fn get_series_latest_ids(&self, series_id: &str, max_ids: usize) -> Vec<String> {
        let url = format!("{JAVBUS_BASE_URL}/series/{series_id}");
        let (code, mut ids) = self.get_ids_from_page(&url, 1).await;
        if code == 200 {
            ids.truncate(max_ids);
            ids
        } else {
            Vec::new()
        }
    }

    pub async fn get_new_ids_by_star_name(&self, star_name: &str) -> (i64, Vec<String>) {
        let url = format!("{JAVBUS_BASE_URL}/search/{}", encode_segment(star_name));
        let (code, ids) = self.get_ids_from_page(&url, 1).await;
        if code != 200 {
            return (code, Vec::new());
        }
        (200, ids.into_iter().take(8).collect())
    }

    pub async fn check_star_exists(&self, star_name: &str) -> (i64, Option<StarInfo>) {
        let url = format!("{JAVBUS_BASE_URL}/searchstar/{}", encode_segment(star_name));
        let (code, body) = self.send_get(&url, None, true).await;
        if code != 200 {
            return (code, None);
        }
        let Some(html) = body else {
            return (code, None);
        };
        let doc = Html::parse_document(&html);
        let Some(box_el) = doc.select(&selector(".avatar-box.text-center")).next() else {
            return (404, None);
        };
        let href = box_el
            .attr("href")
            .or_else(|| {
                box_el
                    .select(&selector("a"))
                    .next()
                    .and_then(|a| a.attr("href"))
            })
            .unwrap_or("");
        let Some(star_id) = href.split("star/").nth(1) else {
            return (404, None);
        };
        let star_id = star_id.trim_end_matches('/').to_string();
        let Some(res_star_name) = box_el
            .select(&selector("img"))
            .next()
            .and_then(|img| img.attr("title"))
        else {
            return (404, None);
        };
        if star_id.is_empty() || res_star_name.is_empty() {
            return (404, None);
        }
        (
            200,
            Some(StarInfo {
                star_name: res_star_name.to_string(),
                star_id,
            }),
        )
    }

    pub async fn fuzzy_search_stars(&self, text: &str) -> (i64, Vec<String>) {
        let url = format!("{JAVBUS_BASE_URL}/searchstar/{}", encode_segment(text));
        let (code, body) = self.send_get(&url, None, true).await;
        if code != 200 {
            return (code, Vec::new());
        }
        let html = body.unwrap_or_default();
        let doc = Html::parse_document(&html);
        let mut names: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for box_el in doc.select(&selector(".avatar-box.text-center")) {
            if let Some(title) = box_el
                .select(&selector("img"))
                .next()
                .and_then(|img| img.attr("title"))
                && !title.is_empty()
                && seen.insert(title.to_string())
            {
                names.push(title.to_string());
            }
        }
        if names.is_empty() {
            return (404, Vec::new());
        }
        (200, names)
    }

    pub async fn build_latest_works(&self, ids: &[String]) -> Vec<JavBusWork> {
        let ids: Vec<String> = ids.iter().take(20).cloned().collect();
        if ids.is_empty() {
            return Vec::new();
        }
        let futs = ids
            .into_iter()
            .map(|id| async move { self.get_av_meta(&id, self.uncensored).await });
        futures_util::future::join_all(futs).await
    }

    async fn javbus_magnets_part(&self, av_id: &str, limit: usize) -> Vec<MagnetLink> {
        let work = self.get_av_meta(av_id, self.uncensored).await;
        if !work.magnets.is_empty() {
            source_ok("javbus.magnet");
            return work.magnets.into_iter().take(limit).collect();
        }
        if !work.title.is_empty() || !work.img.is_empty() {
            source_ok("javbus.magnet");
        } else {
            source_fail("javbus.magnet", "empty metadata");
        }
        Vec::new()
    }

    async fn missav_magnets_part(&self, av_id: &str) -> Vec<MagnetLink> {
        let Some(missav) = &self.missav else {
            return Vec::new();
        };
        match missav.get_work_detail(av_id).await {
            Some(work) => work.magnets,
            None => Vec::new(),
        }
    }

    async fn sukebei_magnets_part(&self, av_id: &str, limit: usize) -> Vec<MagnetLink> {
        let Some(search) = &self.magnet_search else {
            return Vec::new();
        };
        search.search(av_id, limit, 20).await
    }

    pub async fn get_av_magnets(&self, av_id: &str, limit: usize) -> Vec<MagnetLink> {
        let per_source = Duration::from_secs_f64(self.javbus_timeout.clamp(0.1, 6.0));
        let overall = Duration::from_secs_f64(self.javbus_timeout.clamp(0.1, 12.0));
        let started = tokio::time::Instant::now();
        let deadline = started + overall;
        let mut unordered: FuturesUnordered<MagnetPartFuture<'_>> = FuturesUnordered::new();
        unordered.push(boxed_part(async move {
            let r = tokio::time::timeout(per_source, self.javbus_magnets_part(av_id, limit))
                .await
                .unwrap_or_default();
            (0usize, r)
        }));
        unordered.push(boxed_part(async move {
            let r = tokio::time::timeout(per_source, self.missav_magnets_part(av_id))
                .await
                .unwrap_or_default();
            (1usize, r)
        }));
        unordered.push(boxed_part(async move {
            let r = tokio::time::timeout(per_source, self.sukebei_magnets_part(av_id, limit))
                .await
                .unwrap_or_default();
            (2usize, r)
        }));

        let mut groups: Vec<Vec<MagnetLink>> = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(remaining, unordered.next()).await {
                Ok(Some((_idx, group))) => {
                    if !group.is_empty() {
                        groups.push(group);
                    }
                    if merge_magnets(&groups, 10_000).len() >= limit {
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        merge_magnets(&groups, limit)
    }
}

pub fn parse_javbus_magnets(html: &str) -> Vec<MagnetLink> {
    let doc = Html::parse_document(html);
    let mut magnets: Vec<MagnetLink> = Vec::new();
    for tr in doc.select(&selector("tr")) {
        let tds: Vec<ElementRef> = tr.select(&selector("td")).collect();
        if tds.is_empty() {
            continue;
        }
        let Some(link_anchor) = tds[0].select(&selector("a")).next() else {
            continue;
        };
        let link = link_anchor.attr("href").unwrap_or("").trim();
        if link.is_empty() {
            continue;
        }
        let title_lower = text_no_sep(&link_anchor).to_lowercase();
        let mut uc = title_lower.contains("uncensor")
            || title_lower.contains("無修正")
            || title_lower.contains("无修正")
            || title_lower.contains("无码")
            || title_lower.contains("無碼");
        let mut hd = false;
        let mut zm = false;
        for a in tds[0].select(&selector("a")) {
            let t = text_no_sep(&a);
            if t == "高清" {
                hd = true;
            } else if t == "字幕" {
                zm = true;
            }
        }
        let raw_text_lower = text_no_sep(&tds[0]).to_lowercase();
        if raw_text_lower.contains("uncensor")
            || raw_text_lower.contains("無修正")
            || raw_text_lower.contains("无修正")
            || raw_text_lower.contains("无码")
            || raw_text_lower.contains("無碼")
        {
            uc = true;
        }
        let _ = uc;
        let size = tds
            .get(1)
            .map(|td| {
                let anchor = td.select(&selector("a")).next();
                match anchor {
                    Some(a) => text_no_sep(&a).trim().to_string(),
                    None => text_spaced(td).trim().to_string(),
                }
            })
            .unwrap_or_default();
        let mut tags: Vec<String> = Vec::new();
        if hd {
            tags.push("HD".to_string());
        }
        if zm {
            tags.push("中字".to_string());
        }
        if uc {
            tags.push("无码".to_string());
        }
        magnets.push(MagnetLink {
            title: String::new(),
            magnet: link.to_string(),
            size,
            source: "javbus".to_string(),
            tags,
            seeders: 0,
        });
    }
    magnets
}

fn filter_nice_magnets(magnets: Vec<MagnetLink>, tag: &str) -> Vec<MagnetLink> {
    if magnets.is_empty() {
        return Vec::new();
    }
    if magnets.len() == 1 {
        return magnets;
    }
    let filtered: Vec<MagnetLink> = magnets
        .iter()
        .filter(|m| m.tags.iter().any(|t| t == tag))
        .cloned()
        .collect();
    if filtered.is_empty() {
        magnets
    } else {
        filtered
    }
}

type MagnetPartFuture<'a> = Pin<Box<dyn Future<Output = (usize, Vec<MagnetLink>)> + Send + 'a>>;

fn boxed_part<'a, F>(fut: F) -> MagnetPartFuture<'a>
where
    F: Future<Output = (usize, Vec<MagnetLink>)> + Send + 'a,
{
    Box::pin(fut)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_magnet_table() {
        let html = r#"<table><tr>
            <td><a href="magnet:?xt=urn:btih:AAA">ABC 無碼</a><a>高清</a><a>字幕</a></td>
            <td><a>1.2GB</a></td>
        </tr><tr>
            <td><a href="magnet:?xt=urn:btih:BBB">BCD</a></td>
            <td><a>800MB</a></td>
        </tr></table>"#;
        let magnets = parse_javbus_magnets(html);
        assert_eq!(magnets.len(), 2);
        assert_eq!(magnets[0].magnet, "magnet:?xt=urn:btih:AAA");
        assert_eq!(magnets[0].size, "1.2GB");
        assert!(magnets[0].tags.contains(&"HD".to_string()));
        assert!(magnets[0].tags.contains(&"中字".to_string()));
        assert!(magnets[0].tags.contains(&"无码".to_string()));
    }

    #[test]
    fn parses_series_link() {
        let html = r#"<nav><a href="/series/srv">追撃ピストントントーン！</a></nav>"#;
        let doc = Html::parse_document(html);
        let link = doc
            .select(&selector("a[href*=\"/series/\"]"))
            .next()
            .unwrap();
        assert_eq!(text_spaced(&link).trim(), "追撃ピストントントーン！");
        let sid = link
            .attr("href")
            .unwrap()
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap();
        assert_eq!(sid, "srv");
    }

    #[test]
    fn parses_star_avatar_box() {
        let html =
            r#"<a class="avatar-box text-center" href="/star/abc123"><img title="三上悠亜"></a>"#;
        let doc = Html::parse_document(html);
        let el = doc
            .select(&selector(".avatar-box.text-center"))
            .next()
            .unwrap();
        assert_eq!(el.attr("href").unwrap(), "/star/abc123");
        assert_eq!(
            el.select(&selector("img"))
                .next()
                .and_then(|i| i.attr("title"))
                .unwrap(),
            "三上悠亜"
        );
    }
}
