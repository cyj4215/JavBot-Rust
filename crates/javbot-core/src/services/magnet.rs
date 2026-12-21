use crate::cache::{CacheStats, TtlCache};
use crate::health::{source_fail, source_ok};
use crate::models::MagnetLink;
use crate::services::html_util::{selector, text_spaced};
use crate::services::http::HttpClient;
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use regex::Regex;
use scraper::{Html, Selector};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

pub const SUKEBEI_BASE_URL: &str = "https://sukebei.nyaa.si";
pub const DEFAULT_MAGNET_SEARCH_TIMEOUT: u64 = 20;
pub const DEFAULT_MAGNET_LIMIT: usize = 5;
pub const DEFAULT_MAGNET_CACHE_TTL: i64 = 300;
pub const DEFAULT_MAGNET_CACHE_SIZE: usize = 512;
pub const SUKEBEI_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

static BTIH_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)btih:([0-9a-zA-Z]+)").unwrap());
static SIZE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\d+(?:\.\d+)?\s*(?:GB|MB|TB)").unwrap());
static AV_CODE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z]{2,10}[-_ ]?\d{2,6}$").unwrap());
static NON_ALNUM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^A-Z0-9]").unwrap());
static SEEDERS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)").unwrap());

fn tag_priority(tag: &str) -> i64 {
    match tag {
        "中字" => 3,
        "HD" => 2,
        "无码" => 1,
        _ => 0,
    }
}

/// Stable identity for a torrent: info-hash when present, otherwise the raw link.
pub fn magnet_key(link: &MagnetLink) -> String {
    if let Some(caps) = BTIH_RE.captures(&link.magnet) {
        return format!("btih:{}", caps[1].to_lowercase());
    }
    format!("url:{}", link.magnet.trim().to_lowercase())
}

fn is_blank_size(size: &str) -> bool {
    let s = size.trim();
    s.is_empty() || s.eq_ignore_ascii_case("unknown")
}

fn merge_pair(existing: MagnetLink, incoming: MagnetLink) -> MagnetLink {
    let size = if is_blank_size(&existing.size) && !is_blank_size(&incoming.size) {
        incoming.size.clone()
    } else {
        existing.size.clone()
    };
    let mut tags: Vec<String> = Vec::new();
    for tag in existing.tags.iter().chain(incoming.tags.iter()) {
        if !tags.contains(tag) {
            tags.push(tag.clone());
        }
    }
    let title_raw = if existing.title.is_empty() {
        incoming.title.as_str()
    } else {
        existing.title.as_str()
    };
    MagnetLink {
        title: title_raw.trim().to_string(),
        magnet: existing.magnet,
        size,
        source: if existing.source.is_empty() {
            incoming.source
        } else {
            existing.source
        },
        tags,
        seeders: existing.seeders.max(incoming.seeders),
    }
}

fn rank_key(link: &MagnetLink) -> (i64, i64, i64) {
    let tags: HashSet<&str> = link.tags.iter().map(String::as_str).collect();
    let tag_score: i64 = tags.iter().map(|t| tag_priority(t)).sum();
    let has_zh = if tags.contains("中字") { 1 } else { 0 };
    (tag_score, has_zh, link.seeders)
}

/// Best first: 中字/HD tags, then seeders. Stable for equal scores.
pub fn rank_magnets(links: Vec<MagnetLink>) -> Vec<MagnetLink> {
    let mut links = links;
    links.sort_by_key(|a| std::cmp::Reverse(rank_key(a)));
    links
}

/// Merge source groups, dedup by info-hash, enrich fields, rank and cap.
pub fn merge_magnets(groups: &[Vec<MagnetLink>], limit: usize) -> Vec<MagnetLink> {
    let limit = limit.max(1);
    let mut merged: HashMap<String, MagnetLink> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for group in groups {
        for link in group {
            if link.magnet.trim().is_empty() {
                continue;
            }
            let key = magnet_key(link);
            match merged.remove(&key) {
                None => {
                    order.push(key.clone());
                    merged.insert(key, link.clone());
                }
                Some(existing) => {
                    merged.insert(key, merge_pair(existing, link.clone()));
                }
            }
        }
    }
    let mut values: Vec<MagnetLink> = order
        .into_iter()
        .filter_map(|k| merged.remove(&k))
        .collect();
    values = rank_magnets(values);
    values.truncate(limit);
    values
}

/// Pull a human-readable size (e.g. 1.2 GB) out of a magnet row.
pub fn extract_size(text: &str) -> String {
    SIZE_RE
        .find(text)
        .map(|m| m.as_str().to_string())
        .unwrap_or_default()
}

/// Result of one magnet lookup, including cache/error provenance for the UI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MagnetLookup {
    pub links: Vec<MagnetLink>,
    pub sources: Vec<String>,
    pub failed: Vec<String>,
    pub cached: bool,
    pub stale: bool,
}

impl MagnetLookup {
    pub fn all_failed(&self) -> bool {
        self.links.is_empty() && self.sources.is_empty() && !self.failed.is_empty()
    }
}

pub type MagnetSourceFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<MagnetLink>, String>> + Send + 'a>>;

/// Run primary magnet sources concurrently with per-source/total budgets,
/// optionally invoking the fallback when fewer than `limit` results exist.
pub async fn collect_magnets<'a>(
    primary: Vec<(String, MagnetSourceFuture<'a>)>,
    limit: usize,
    source_timeout: f64,
    total_timeout: f64,
    fallback_name: &str,
    fallback: Option<MagnetSourceFuture<'a>>,
) -> MagnetLookup {
    let started = tokio::time::Instant::now();
    let source_timeout = source_timeout.max(0.1);
    let total_timeout = total_timeout.max(source_timeout);
    let source_deadline = started + Duration::from_secs_f64(source_timeout);

    let names: Vec<String> = primary.iter().map(|(n, _)| n.clone()).collect();
    let mut pending_names = names.clone();
    let mut unordered: FuturesUnordered<_> = primary
        .into_iter()
        .enumerate()
        .map(|(idx, (_, fut))| async move {
            let res = fut.await;
            (idx, res)
        })
        .collect();

    let mut groups: Vec<Vec<MagnetLink>> = Vec::new();
    let mut succeeded: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();

    loop {
        if unordered.is_empty() {
            break;
        }
        let remaining = source_deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, unordered.next()).await {
            Ok(Some((idx, result))) => {
                let name = names[idx].clone();
                pending_names.retain(|n| n != &name);
                match result {
                    Ok(group) => {
                        succeeded.push(name);
                        if !group.is_empty() {
                            groups.push(group);
                        }
                    }
                    Err(_) => failed.push(name),
                }
                if merge_magnets(&groups, limit).len() >= limit {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    drop(unordered);
    for name in pending_names {
        failed.push(name);
    }

    let mut links = merge_magnets(&groups, limit);
    if links.len() < limit
        && let Some(fb) = fallback
    {
        let elapsed = started.elapsed().as_secs_f64();
        let remaining = total_timeout - elapsed;
        if remaining > 0.0 {
            match tokio::time::timeout(Duration::from_secs_f64(remaining), fb).await {
                Ok(Ok(group)) => {
                    succeeded.push(fallback_name.to_string());
                    if !group.is_empty() {
                        groups.push(group);
                        links = merge_magnets(&groups, limit);
                    }
                }
                Ok(Err(_)) => failed.push(fallback_name.to_string()),
                Err(_) => failed.push(fallback_name.to_string()),
            }
        } else {
            failed.push(fallback_name.to_string());
        }
    }

    MagnetLookup {
        links,
        sources: succeeded,
        failed,
        cached: false,
        stale: false,
    }
}

/// Search sukebei.nyaa.si for magnet links with caching and fallback variations.
pub struct MagnetSearch {
    cache: TtlCache,
    client: Arc<HttpClient>,
}

impl MagnetSearch {
    pub fn new(proxy_addr: &str, cache_ttl: i64, persist_path: Option<PathBuf>) -> Self {
        let client = Arc::new(HttpClient::new_or_default(
            proxy_addr,
            Duration::from_secs(DEFAULT_MAGNET_SEARCH_TIMEOUT),
        ));
        Self::with_client(client, cache_ttl, persist_path)
    }

    pub fn with_client(
        client: Arc<HttpClient>,
        cache_ttl: i64,
        persist_path: Option<PathBuf>,
    ) -> Self {
        Self {
            cache: TtlCache::new(DEFAULT_MAGNET_CACHE_SIZE, cache_ttl, persist_path, None),
            client,
        }
    }

    pub fn cache(&self) -> &TtlCache {
        &self.cache
    }

    pub fn stats(&self) -> CacheStats {
        self.cache.stats()
    }

    pub fn save_cache(&self) {
        self.cache.save(false);
    }

    pub async fn search(&self, query: &str, limit: usize, timeout: u64) -> Vec<MagnetLink> {
        let q = query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        let limit = limit.clamp(1, 10);
        let timeout = timeout.clamp(5, 60);
        let cache_key = (q.to_lowercase(), limit);
        if let Some(cached) = self.cache.get_as::<_, Vec<MagnetLink>>(&cache_key) {
            return cached;
        }
        let results = self.search_variations(q, limit, timeout).await;
        if !results.is_empty()
            && let Ok(value) = serde_json::to_value(&results)
        {
            self.cache.set(&cache_key, value, None, true);
        }
        results
    }

    pub fn looks_like_code(query: &str) -> bool {
        AV_CODE_RE.is_match(query.trim())
    }

    pub fn matches_code(title: &str, code: &str) -> bool {
        let upper_code = code.to_uppercase();
        let upper_title = title.to_uppercase();
        let normalized_code = NON_ALNUM_RE.replace_all(&upper_code, "");
        let normalized_title = NON_ALNUM_RE.replace_all(&upper_title, "");
        !normalized_code.is_empty() && normalized_title.contains(normalized_code.as_ref())
    }

    pub async fn search_variations(&self, q: &str, limit: usize, timeout: u64) -> Vec<MagnetLink> {
        let mut results = self.do_search(q, limit, timeout).await;
        if !results.is_empty() {
            return results;
        }
        let _ = &mut results;
        let mut variants: Vec<String> = Vec::new();
        if q.contains('-') {
            let alt = q.replace('-', "");
            if alt != q && !variants.contains(&alt) {
                variants.push(alt);
            }
        }
        if q.contains('-') && q.chars().count() > 3 {
            let prefix = q.split('-').next().unwrap_or("").trim().to_string();
            if !prefix.is_empty() && !variants.contains(&prefix) {
                variants.push(prefix);
            }
        }
        if q.contains('-') {
            let parts: Vec<&str> = q.split('-').collect();
            if parts.len() > 1 {
                let last = parts[parts.len() - 1].trim();
                if !last.is_empty() && last.chars().all(|c| c.is_ascii_digit()) {
                    let num = last.to_string();
                    if !variants.contains(&num) {
                        variants.push(num);
                    }
                }
            }
        }
        if variants.is_empty() {
            return Vec::new();
        }

        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
        let mut unordered: FuturesUnordered<_> = variants
            .iter()
            .enumerate()
            .map(|(idx, variant)| async move {
                let r = self.do_search(variant, limit, timeout).await;
                (idx, r)
            })
            .collect();
        let mut done: Vec<(usize, Vec<MagnetLink>)> = Vec::new();
        loop {
            match tokio::time::timeout_at(deadline, unordered.next()).await {
                Ok(Some((idx, mut r))) => {
                    if !r.is_empty() {
                        if Self::looks_like_code(q) {
                            r.retain(|item| Self::matches_code(&item.title, q));
                        }
                        if !r.is_empty() {
                            done.push((idx, r));
                        }
                    }
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        if done.is_empty() {
            return Vec::new();
        }
        done.sort_by_key(|(idx, _)| *idx);
        done.into_iter().next().map(|(_, r)| r).unwrap_or_default()
    }

    pub async fn do_search(&self, q: &str, limit: usize, timeout: u64) -> Vec<MagnetLink> {
        let resp = match self
            .client
            .get_raw_with_query(
                &format!("{SUKEBEI_BASE_URL}/"),
                &[("q", q)],
                &[("User-Agent", SUKEBEI_UA)],
                Some(Duration::from_secs(timeout.max(1))),
            )
            .await
        {
            Ok(resp) => resp,
            Err(_) => {
                source_fail("sukebei", "request error");
                return Vec::new();
            }
        };
        if resp.status != 200 {
            source_fail("sukebei", format!("http {}", resp.status));
            return Vec::new();
        }
        source_ok("sukebei");
        let doc = Html::parse_document(&resp.text);
        let row_sel = selector("table.torrent-list tbody tr");
        let mut rows: Vec<_> = doc.select(&row_sel).collect();
        if rows.is_empty() {
            let fallback_sel = selector("tbody tr");
            rows = doc.select(&fallback_sel).collect();
        }
        let td_sel = selector("td");
        let a_sel = selector("a");
        let magnet_sel = Selector::parse("a[href^=\"magnet:\"]").unwrap();
        let results = parse_sukebei_rows(&rows, &td_sel, &a_sel, &magnet_sel, limit);
        if results.is_empty() {
            // parsing an empty table is valid (no results); do not mark failure
            return results;
        }
        results
    }
}

fn parse_sukebei_rows(
    rows: &[scraper::ElementRef<'_>],
    td_sel: &Selector,
    a_sel: &Selector,
    magnet_sel: &Selector,
    limit: usize,
) -> Vec<MagnetLink> {
    let mut results: Vec<MagnetLink> = Vec::new();
    for row in rows {
        let tds: Vec<_> = row.select(td_sel).collect();
        if tds.len() < 2 {
            continue;
        }
        let title_tag = tds[1].select(a_sel).find(|a| {
            let classes = a.attr("class").unwrap_or("");
            !classes.split_whitespace().any(|c| c == "comments")
        });
        let Some(title_tag) = title_tag else {
            continue;
        };
        let title = {
            let attr_title = title_tag.attr("title").unwrap_or("").trim();
            if !attr_title.is_empty() {
                attr_title.to_string()
            } else {
                text_spaced(&title_tag).trim().to_string()
            }
        };
        let magnet = row
            .select(magnet_sel)
            .next()
            .and_then(|a| a.attr("href"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if title.is_empty() || magnet.is_empty() {
            continue;
        }
        let size = tds
            .get(3)
            .map(|td| text_spaced(td).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Unknown".to_string());
        let seeders = tds
            .get(4)
            .map(|td| {
                let text = text_spaced(td);
                SEEDERS_RE
                    .captures(text.trim())
                    .and_then(|c| c[1].parse::<u64>().ok())
                    .map(|v| v.min(i64::MAX as u64) as i64)
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        results.push(MagnetLink {
            title,
            magnet,
            size,
            source: "sukebei".to_string(),
            tags: Vec::new(),
            seeders,
        });
        if results.len() >= limit {
            break;
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(magnet: &str) -> MagnetLink {
        MagnetLink {
            magnet: magnet.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn magnet_key_prefers_info_hash() {
        assert_eq!(
            magnet_key(&link("magnet:?xt=urn:btih:ABCDEF123&dn=x")),
            "btih:abcdef123"
        );
        assert_eq!(magnet_key(&link("  Magnet:ABC  ")), "url:magnet:abc");
    }

    #[test]
    fn merge_dedups_and_enriches() {
        let a = MagnetLink {
            magnet: "magnet:?xt=urn:btih:AAA".to_string(),
            size: "".to_string(),
            source: "javbus".to_string(),
            ..Default::default()
        };
        let b = MagnetLink {
            magnet: "magnet:?xt=urn:btih:aaa&tr=2".to_string(),
            title: "Title".to_string(),
            size: "1.2 GB".to_string(),
            source: "sukebei".to_string(),
            tags: vec!["中字".to_string(), "HD".to_string()],
            seeders: 42,
        };
        let merged = merge_magnets(&[vec![a], vec![b]], 5);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].title, "Title");
        assert_eq!(merged[0].size, "1.2 GB");
        assert_eq!(merged[0].source, "javbus");
        assert_eq!(merged[0].seeders, 42);
        assert_eq!(merged[0].tags, vec!["中字".to_string(), "HD".to_string()]);
    }

    #[test]
    fn rank_orders_by_tags_then_seeders() {
        let plain = MagnetLink {
            magnet: "magnet:a".into(),
            tags: vec![],
            seeders: 100,
            ..Default::default()
        };
        let hd = MagnetLink {
            magnet: "magnet:b".into(),
            tags: vec!["HD".into()],
            seeders: 1,
            ..Default::default()
        };
        let zh = MagnetLink {
            magnet: "magnet:c".into(),
            tags: vec!["中字".into()],
            seeders: 0,
            ..Default::default()
        };
        let ranked = rank_magnets(vec![plain, hd, zh]);
        assert_eq!(ranked[0].magnet, "magnet:c");
        assert_eq!(ranked[1].magnet, "magnet:b");
        assert_eq!(ranked[2].magnet, "magnet:a");
    }

    #[test]
    fn extract_size_works() {
        assert_eq!(extract_size("1.2 GB / 800 mb"), "1.2 GB");
        assert_eq!(extract_size("no size"), "");
    }

    #[test]
    fn parse_sukebei_html() {
        let html = r#"
        <table class="torrent-list"><tbody>
          <tr>
            <td></td>
            <td><a href="/view/1" class="comments">comment</a><a href="/view/1" title="Test Title">Test Title</a></td>
            <td></td>
            <td>1.2 GiB</td>
            <td>42 / 7</td>
            <td><a href="magnet:?xt=urn:btih:abc123">Magnet</a></td>
          </tr>
        </tbody></table>"#;
        let doc = Html::parse_document(html);
        let rows: Vec<_> = doc
            .select(&selector("table.torrent-list tbody tr"))
            .collect();
        let td_sel = selector("td");
        let a_sel = selector("a");
        let magnet_sel = Selector::parse("a[href^=\"magnet:\"]").unwrap();
        let parsed = parse_sukebei_rows(&rows, &td_sel, &a_sel, &magnet_sel, 5);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].title, "Test Title");
        assert_eq!(parsed[0].size, "1.2 GiB");
        assert_eq!(parsed[0].seeders, 42);
    }

    #[test]
    fn code_matching_rejects_unrelated() {
        assert!(MagnetSearch::looks_like_code("MIZD-537"));
        assert!(!MagnetSearch::looks_like_code("537"));
        assert!(MagnetSearch::matches_code("MIZD-537 title", "MIZD-537"));
        assert!(!MagnetSearch::matches_code("Random video 537", "MIZD-537"));
    }
}
