use crate::cache::TtlCache;
use crate::models::ActorSearchResult;
use crate::services::html_util::{selector, text_no_sep};
use crate::services::http::HttpClient;
use crate::services::sources::javdb::JavDbScraper;
use crate::services::sources::missav::MissavService;
use chrono::{Datelike, NaiveDate, Utc};
use parking_lot::Mutex;
use regex::Regex;
use scraper::Html;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

const ROOKIE_SOURCE: &str = "https://joyu-data.com";
const FETCH_TIMEOUT_S: f64 = 20.0;
const OVERALL_TIMEOUT_S: f64 = 30.0;

static DEBUT_DATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{1,2})月(\d{1,2})日").unwrap());

pub fn parse_recent_debuts(html: &str, today: NaiveDate) -> Vec<ActorSearchResult> {
    let doc = Html::parse_document(html);
    let card_sel = selector("#recent + .grid-actress a.acard[href^=\"/actress/\"]");
    let mut results: Vec<(String, (NaiveDate, ActorSearchResult))> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for card in doc.select(&card_sel) {
        let Some(name_tag) = card.select(&selector(".nm")).next() else {
            continue;
        };
        let Some(date_tag) = card.select(&selector(".sub")).next() else {
            continue;
        };
        let name = text_no_sep(&name_tag).trim().to_string();
        let date_text = text_no_sep(&date_tag);
        let Some(caps) = DEBUT_DATE_RE.captures(date_text.trim()) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let month: u32 = caps[1].parse().unwrap_or(0);
        let day: u32 = caps[2].parse().unwrap_or(0);
        let Some(mut debut) = NaiveDate::from_ymd_opt(today.year(), month, day) else {
            continue;
        };
        if (debut - today).num_days() > 180 {
            match NaiveDate::from_ymd_opt(today.year() - 1, month, day) {
                Some(prev) => debut = prev,
                None => continue,
            }
        }
        if debut <= today {
            let href = card.attr("href").unwrap_or("").to_string();
            if !href.is_empty() && !index.contains_key(&href) {
                let idx = results.len();
                index.insert(href.clone(), idx);
                results.push((
                    href.clone(),
                    (
                        debut,
                        ActorSearchResult {
                            name,
                            url: format!("{ROOKIE_SOURCE}{href}"),
                            avatar: String::new(),
                        },
                    ),
                ));
            }
        }
    }
    results.sort_by_key(|a| std::cmp::Reverse(a.1.0));
    results.into_iter().map(|(_, (_, star))| star).collect()
}

pub async fn fetch_recent_debuts(http: &HttpClient) -> Vec<ActorSearchResult> {
    let url = format!("{ROOKIE_SOURCE}/new-actress/");
    let resp = match http.get_raw(&url, &[], Some(Duration::from_secs(12))).await {
        Ok(resp) => resp,
        Err(err) => {
            tracing::warn!("获取近期出道名单失败: {err}");
            return Vec::new();
        }
    };
    if resp.status != 200 {
        tracing::warn!("获取近期出道名单失败: http {}", resp.status);
        return Vec::new();
    }
    let today = Utc::now()
        .with_timezone(&chrono_tz::Asia::Tokyo)
        .date_naive();
    parse_recent_debuts(&resp.text, today)
}

pub struct RankService {
    rank_cache: Arc<TtlCache>,
    refresh_interval: i64,
    default_limit: i64,
    scraper: Option<Arc<JavDbScraper>>,
    missav: Option<Arc<MissavService>>,
    rookie_http: Option<Arc<HttpClient>>,
    last_good: Mutex<HashMap<(i64, i64), Vec<ActorSearchResult>>>,
    warming: AtomicBool,
    task_handle: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

struct WarmingGuard<'a>(&'a AtomicBool);

impl Drop for WarmingGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl RankService {
    pub fn new(
        rank_cache: Arc<TtlCache>,
        refresh_interval: i64,
        javdb_scraper: Option<Arc<JavDbScraper>>,
        default_limit: i64,
        missav_service: Option<Arc<MissavService>>,
        rookie_http: Option<Arc<HttpClient>>,
    ) -> Self {
        Self {
            rank_cache,
            refresh_interval,
            default_limit,
            scraper: javdb_scraper,
            missav: missav_service,
            rookie_http,
            last_good: Mutex::new(HashMap::new()),
            warming: AtomicBool::new(false),
            task_handle: Mutex::new(None),
        }
    }

    pub fn rank_cache(&self) -> &Arc<TtlCache> {
        &self.rank_cache
    }

    pub async fn get_recent_debut_actresses(&self) -> Vec<ActorSearchResult> {
        let cache_key = ("rookie",);
        if let Some(cached) = self
            .rank_cache
            .get_as::<_, Vec<ActorSearchResult>>(&cache_key)
        {
            return cached;
        }
        let Some(http) = &self.rookie_http else {
            return Vec::new();
        };
        let stars = fetch_recent_debuts(http).await;
        if !stars.is_empty()
            && let Ok(value) = serde_json::to_value(&stars)
        {
            self.rank_cache.set(&cache_key, value, None, true);
        }
        stars
    }

    pub fn start_background_refresh(self: &Arc<Self>) {
        {
            let mut guard = self.task_handle.lock();
            if let Some(handle) = guard.as_ref()
                && !handle.is_finished()
            {
                return;
            }
            let this = self.clone();
            let handle = tokio::spawn(async move {
                this.refresh_loop().await;
            });
            *guard = Some(handle);
        }
        tracing::info!("排行榜后台刷新已启动，间隔: {}s", self.refresh_interval);
    }

    pub fn stop_background_refresh(&self) {
        let handle = self.task_handle.lock().take();
        if let Some(handle) = handle {
            handle.abort();
        }
    }

    async fn refresh_loop(self: Arc<Self>) {
        self.warm_cache().await;
        loop {
            let interval = self.refresh_interval.max(1) as u64;
            tokio::time::sleep(Duration::from_secs(interval)).await;
            self.warm_cache().await;
        }
    }

    pub async fn warm_cache(&self) {
        if self.warming.swap(true, Ordering::SeqCst) {
            return;
        }
        let _guard = WarmingGuard(&self.warming);
        for page in 1..=3i64 {
            let cache_key = ("rank", self.default_limit, page);
            if self.rank_cache.get(&cache_key).is_some() {
                continue;
            }
            let result = self.try_javdb_rankings(self.default_limit, page).await;
            match result {
                Some(ref actors) if !actors.is_empty() => {
                    tracing::info!("排行榜预热成功: page={}, {} 个演员", page, actors.len());
                }
                _ => {
                    tracing::warn!("排行榜预热返回空: page={}", page);
                }
            }
        }
    }

    pub async fn get_hot_star_rankings(&self, limit: i64, page: i64) -> Vec<ActorSearchResult> {
        let limit = limit.clamp(1, 50);
        let page = page.clamp(1, 5);
        let cache_key = ("rank", limit, page);
        if let Some(cached) = self
            .rank_cache
            .get_as::<_, Vec<ActorSearchResult>>(&cache_key)
        {
            return cached;
        }

        match tokio::time::timeout(
            Duration::from_secs_f64(OVERALL_TIMEOUT_S),
            self.try_javdb_rankings(limit, page),
        )
        .await
        {
            Ok(Some(result)) if !result.is_empty() => return result,
            Ok(_) => {}
            Err(_) => {
                tracing::warn!("排行榜获取超时({}s)，返回缓存", OVERALL_TIMEOUT_S);
            }
        }

        if page == 1 {
            let fallback_key = ("rank", limit, 1);
            if let Some(fallback) = self
                .rank_cache
                .get_as::<_, Vec<ActorSearchResult>>(&fallback_key)
                && !fallback.is_empty()
            {
                return fallback;
            }
        }
        let fallback = self.last_good.lock().get(&(limit, page)).cloned();
        if let Some(fallback) = fallback
            && !fallback.is_empty()
        {
            tracing::info!("返回缓存排行榜: page={} (上次成功的数据)", page);
            return fallback;
        }
        Vec::new()
    }

    async fn try_javdb_rankings(&self, limit: i64, page: i64) -> Option<Vec<ActorSearchResult>> {
        let Some(scraper) = &self.scraper else {
            tracing::error!("JavDbScraper not set");
            return None;
        };
        tracing::info!("获取 JavDb 排行榜: page={}, limit={}", page, limit);
        match tokio::time::timeout(
            Duration::from_secs_f64(FETCH_TIMEOUT_S),
            scraper.get_actors_ranking(limit.max(1) as usize, page),
        )
        .await
        {
            Ok(actors) if !actors.is_empty() => {
                self.store(limit, page, &actors);
                tracing::info!("JavDb 排行榜获取成功: {} 个演员", actors.len());
                return Some(actors);
            }
            Ok(_) => {
                tracing::warn!("JavDb 排行榜返回空结果");
            }
            Err(_) => {
                tracing::warn!("JavDb 排行榜获取超时({}s)，尝试 MissAV", FETCH_TIMEOUT_S);
            }
        }
        self.try_missav_rankings(limit, page).await
    }

    async fn try_missav_rankings(&self, limit: i64, page: i64) -> Option<Vec<ActorSearchResult>> {
        let missav = self.missav.as_ref()?;
        let request_limit = (limit * page).max(1) as usize;
        let actors = missav.get_top_actresses(request_limit).await;
        let start = ((page - 1) * limit).max(0) as usize;
        let end = (page * limit).max(0) as usize;
        let sliced: Vec<ActorSearchResult> = actors
            .into_iter()
            .skip(start)
            .take(end.saturating_sub(start))
            .collect();
        if sliced.is_empty() {
            tracing::warn!("missav 排行榜返回空结果");
            return None;
        }
        self.store(limit, page, &sliced);
        tracing::info!(
            "missav 排行榜兜底成功: page={}, {} 个演员",
            page,
            sliced.len()
        );
        Some(sliced)
    }

    fn store(&self, limit: i64, page: i64, actors: &[ActorSearchResult]) {
        let cache_key = ("rank", limit, page);
        if let Ok(value) = serde_json::to_value(actors) {
            self.rank_cache.set(&cache_key, value, None, true);
        }
        self.last_good.lock().insert((limit, page), actors.to_vec());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_recent_debuts_orders_and_filters_future() {
        let html = r#"
        <div id="recent"></div>
        <div class="grid-actress">
          <a class="acard" href="/actress/a"><span class="nm">Actress A</span><span class="sub">3月10日</span></a>
          <a class="acard" href="/actress/b"><span class="nm">Actress B</span><span class="sub">12月25日</span></a>
          <a class="acard" href="/actress/c"><span class="nm">Future</span><span class="sub">12月31日</span></a>
        </div>"#;
        let today = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let stars = parse_recent_debuts(html, today);
        let names: Vec<&str> = stars.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["Future", "Actress B"]);
        assert_eq!(stars[0].url, "https://joyu-data.com/actress/c");
    }
}
