use crate::cache::{CacheStats, TtlCache, cache_path};
use crate::config::BotConfig;
use crate::db::{Database, SearchCacheManager};
use crate::health::{source_fail, source_ok};
use crate::models::{
    ActorSearchResult, ActressProfile, JavBusWork, MagnetLink, MergedWork, StarInfo,
};
use crate::rate_limiter::RateLimiter;
use crate::services::http::HttpClient;
use crate::services::i18n::I18nService;
use crate::services::magnet::{MagnetLookup, MagnetSearch, MagnetSourceFuture, collect_magnets};
use crate::services::name_match::NameMatchService;
use crate::services::resolver::ProfileResolver;
use crate::services::sources::javbus::JavBusClient;
use crate::services::sources::javdb::{JavDbScraper, SeriesOption};
use crate::services::sources::missav::MissavService;
use crate::services::sources::rank::{RankService, RookieEntry};
use crate::services::sources::wiki::WikiService;
use crate::util::text::normalize_name;
use parking_lot::Mutex as ParkingMutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const SUGGESTION_CACHE_TTL: i64 = 60;
const CACHE_SCHEMA_VERSION_KEY: &str = "__cache_schema_version__";
const CACHE_SCHEMA_PAYLOAD_KEY: &str = "_cache_schema";
const CACHE_SCHEMA_VERSION: i64 = 4;
const WIKI_USER_AGENT: &str = "tg-jvav-bot/1.0 (https://t.me/My_JavBot_bot)";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Resolution {
    #[serde(default)]
    matched_name: Option<String>,
    #[serde(default)]
    star: Option<StarInfo>,
    #[serde(default)]
    suggestions: Vec<String>,
}

fn resolve_cache_dir() -> PathBuf {
    let env_dir = std::env::var("CACHE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("JAVBOT_CACHE_DIR")
                .ok()
                .filter(|s| !s.trim().is_empty())
        });
    match env_dir {
        Some(dir) => PathBuf::from(dir),
        None => std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("data")
            .join("cache"),
    }
}

fn migrate_cache_schema(schema_caches: &[&TtlCache], profile_cache: &TtlCache) -> bool {
    let saved_all = schema_caches.iter().all(|cache| cache.save(true));
    if !saved_all {
        return true;
    }
    profile_cache.set(
        &CACHE_SCHEMA_VERSION_KEY,
        Value::from(CACHE_SCHEMA_VERSION),
        None,
        false,
    );
    !profile_cache.save(true)
}

fn parse_suggestions(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Series ids stored with the `javdb:` prefix are resolved against JavDb's
/// public series pages; every other id keeps the legacy JavBus path.
fn javdb_series_id(series_id: &str) -> Option<&str> {
    let id = series_id.trim().strip_prefix("javdb:")?.trim();
    if id.is_empty() { None } else { Some(id) }
}

/// Facade coordinating all data-source services.
pub struct ActressService {
    latest_limit: i64,
    top_limit: i64,
    uncensored: bool,
    magnet_source_timeout: f64,
    magnet_total_timeout: f64,
    pub i18n: I18nService,
    javbus: Arc<JavBusClient>,
    missav_svc: Arc<MissavService>,
    javdb_scraper: Arc<JavDbScraper>,
    magnet_search: Arc<MagnetSearch>,
    wiki_svc: Arc<WikiService>,
    resolver: ProfileResolver,
    rank_svc: Arc<RankService>,
    av_meta_cache: Arc<TtlCache>,
    wiki_page_cache: Arc<TtlCache>,
    rank_cache: Arc<TtlCache>,
    javdb_cache: Arc<TtlCache>,
    missav_cache: Arc<TtlCache>,
    magnet_cache: Arc<TtlCache>,
    magnet_last_good: Arc<TtlCache>,
    profile_cache: Arc<TtlCache>,
    resolution_cache: Arc<TtlCache>,
    search_cache: Option<SearchCacheManager>,
    cache_flush_lock: ParkingMutex<()>,
    cache_schema_pending: AtomicBool,
}

impl ActressService {
    pub fn new(config: &BotConfig) -> Result<Arc<Self>, String> {
        let cache_dir = resolve_cache_dir();
        let http = Arc::new(HttpClient::new(
            &config.proxy_addr,
            Duration::from_secs(20),
        )?);
        let javbus_limiter = Arc::new(RateLimiter::new(0.5));
        let wiki_limiter = Arc::new(RateLimiter::new(1.0));

        let magnet_search = Arc::new(MagnetSearch::with_client(
            http.clone(),
            config.magnet_cache_ttl,
            Some(cache_path(&cache_dir, "sukebei.json")),
        ));
        let magnet_cache = Arc::new(TtlCache::new(
            1024,
            config.magnet_cache_ttl,
            Some(cache_path(&cache_dir, "magnet_results.json")),
            None,
        ));
        let magnet_last_good = Arc::new(TtlCache::new(
            1024,
            config.magnet_stale_ttl,
            Some(cache_path(&cache_dir, "magnet_last_good.json")),
            None,
        ));
        let profile_cache = Arc::new(TtlCache::new(
            2048,
            config.profile_cache_ttl,
            Some(cache_path(&cache_dir, "profile.json")),
            Some(Value::String(CACHE_SCHEMA_VERSION_KEY.to_string())),
        ));
        let resolution_cache = Arc::new(TtlCache::new(4096, 7 * 24 * 3600, None, None));
        let av_meta_cache = Arc::new(TtlCache::new(
            4096,
            43200,
            Some(cache_path(&cache_dir, "av_meta.json")),
            None,
        ));
        let wiki_page_cache = Arc::new(TtlCache::new(
            2048,
            3600,
            Some(cache_path(&cache_dir, "wiki_page.json")),
            None,
        ));
        let rank_cache = Arc::new(TtlCache::new(
            32,
            config.rank_cache_ttl,
            Some(cache_path(&cache_dir, "rank.json")),
            None,
        ));
        let javdb_cache = Arc::new(TtlCache::new(
            512,
            21600,
            Some(cache_path(&cache_dir, "javdb.json")),
            None,
        ));
        let missav_cache = Arc::new(TtlCache::new(
            1024,
            21600,
            Some(cache_path(&cache_dir, "missav.json")),
            None,
        ));

        let missav_svc = Arc::new(MissavService::new(missav_cache.clone(), http.clone()));
        let javdb_scraper = Arc::new(JavDbScraper::new(javdb_cache.clone(), http.clone()));
        let javbus = Arc::new(JavBusClient::new(
            http.clone(),
            av_meta_cache.clone(),
            javbus_limiter,
            config.uncensored,
            Some(missav_svc.clone()),
            Some(magnet_search.clone()),
        ));
        let wiki_svc = Arc::new(WikiService::new(
            http.clone(),
            wiki_page_cache.clone(),
            wiki_limiter,
            WIKI_USER_AGENT,
        ));
        let name_match = Arc::new(NameMatchService::new());
        let resolver = ProfileResolver::new(
            name_match,
            wiki_svc.clone(),
            javbus.clone(),
            Some(missav_svc.clone()),
        );
        let rank_svc = Arc::new(RankService::new(
            rank_cache.clone(),
            config.rank_cache_ttl,
            Some(javdb_scraper.clone()),
            config.rank_limit_default,
            Some(missav_svc.clone()),
            Some(http.clone()),
        ));

        let search_cache = if config.sqlite_path.trim().is_empty() {
            None
        } else {
            let db = Database::new(&config.sqlite_path);
            match db.initialize() {
                Ok(()) => {
                    if let Ok(conn) = rusqlite::Connection::open(&config.sqlite_path) {
                        let _ = conn.execute(
                            "DELETE FROM name_resolutions WHERE star_name IS NULL OR TRIM(star_name) = ''",
                            [],
                        );
                    }
                    Some(SearchCacheManager::new(&config.sqlite_path))
                }
                Err(err) => {
                    tracing::warn!("初始化搜索缓存 SQLite 失败，将不使用二级缓存: {err}");
                    None
                }
            }
        };

        let schema_caches: [&TtlCache; 6] = [
            &av_meta_cache,
            &wiki_page_cache,
            &rank_cache,
            &javdb_cache,
            &magnet_cache,
            &magnet_last_good,
        ];
        let version = profile_cache
            .get(&CACHE_SCHEMA_VERSION_KEY)
            .and_then(|v| v.as_i64());
        let mut pending = version != Some(CACHE_SCHEMA_VERSION);
        if pending {
            for cache in schema_caches {
                cache.clear(false);
            }
            profile_cache.clear(false);
            pending = migrate_cache_schema(&schema_caches, &profile_cache);
        }

        Ok(Arc::new(Self {
            latest_limit: config.latest_limit,
            top_limit: config.top_limit,
            uncensored: config.uncensored,
            magnet_source_timeout: config.magnet_source_timeout as f64,
            magnet_total_timeout: config.magnet_total_timeout as f64,
            i18n: I18nService::new(&config.i18n_default_language),
            javbus,
            missav_svc,
            javdb_scraper,
            magnet_search,
            wiki_svc,
            resolver,
            rank_svc,
            av_meta_cache,
            wiki_page_cache,
            rank_cache,
            javdb_cache,
            missav_cache,
            magnet_cache,
            magnet_last_good,
            profile_cache,
            resolution_cache,
            search_cache,
            cache_flush_lock: ParkingMutex::new(()),
            cache_schema_pending: AtomicBool::new(pending),
        }))
    }

    fn schema_caches(&self) -> [&TtlCache; 6] {
        [
            &self.av_meta_cache,
            &self.wiki_page_cache,
            &self.rank_cache,
            &self.javdb_cache,
            &self.magnet_cache,
            &self.magnet_last_good,
        ]
    }

    pub async fn get_av_meta(&self, av_id: &str) -> JavBusWork {
        self.javbus.get_av_meta(av_id, self.uncensored).await
    }

    pub async fn get_av_series(&self, av_id: &str) -> Option<(String, String)> {
        self.javbus.get_av_series(av_id).await
    }

    pub async fn get_series_latest_ids(&self, series_id: &str, max_ids: usize) -> Vec<String> {
        if let Some(id) = javdb_series_id(series_id) {
            self.javdb_scraper.get_series_latest_ids(id, max_ids).await
        } else {
            self.javbus.get_series_latest_ids(series_id, max_ids).await
        }
    }

    pub async fn get_series_directory(&self, page: i64, limit: usize) -> Vec<SeriesOption> {
        self.javdb_scraper.get_series_directory(page, limit).await
    }

    /// Like [`Self::get_series_directory`], but distinguishes a failed fetch
    /// (`None`) from a directory page without valid entries (`Some(vec![])`).
    pub async fn get_series_directory_checked(
        &self,
        page: i64,
        limit: usize,
    ) -> Option<Vec<SeriesOption>> {
        self.javdb_scraper
            .get_series_directory_checked(page, limit)
            .await
    }

    pub async fn get_av_magnets_async(&self, av_id: &str, limit: usize) -> MagnetLookup {
        let key = (av_id, limit, self.uncensored);
        if let Some(cached) = self.magnet_cache.get_as::<_, Vec<MagnetLink>>(&key) {
            return MagnetLookup {
                links: cached,
                cached: true,
                ..Default::default()
            };
        }
        let source_timeout = self.magnet_source_timeout.max(0.1);
        let total_timeout = self.magnet_total_timeout.max(source_timeout);

        let javbus_fut: MagnetSourceFuture<'_> = Box::pin(async move {
            let work = self.javbus.get_av_meta(av_id, self.uncensored).await;
            if !work.magnets.is_empty() || !work.title.is_empty() || !work.img.is_empty() {
                source_ok("javbus.magnet");
            } else {
                source_fail("javbus.magnet", "empty metadata");
            }
            Ok(work.magnets)
        });
        let missav_fut: MagnetSourceFuture<'_> = Box::pin(async move {
            let work = self.missav_svc.get_work_detail(av_id).await;
            Ok(work.map(|w| w.magnets).unwrap_or_default())
        });
        let sukebei_fut: MagnetSourceFuture<'_> = Box::pin(async move {
            let timeout = (self.magnet_source_timeout + 2.0).max(5.0) as u64;
            let mags = self.magnet_search.search(av_id, limit, timeout).await;
            Ok(mags)
        });
        let fallback_fut: MagnetSourceFuture<'_> = Box::pin(async move {
            let mags = self.javdb_scraper.get_magnets(av_id, limit).await;
            Ok(mags)
        });

        let lookup = collect_magnets(
            vec![
                ("javbus".to_string(), javbus_fut),
                ("missav".to_string(), missav_fut),
                ("sukebei".to_string(), sukebei_fut),
            ],
            limit,
            source_timeout,
            total_timeout,
            "javdb",
            Some(fallback_fut),
        )
        .await;

        if !lookup.links.is_empty() {
            if let Ok(payload) = serde_json::to_value(&lookup.links) {
                self.magnet_cache.set(&key, payload.clone(), None, true);
                self.magnet_last_good.set(&key, payload, None, true);
            }
            return lookup;
        }
        if let Some(stale) = self.magnet_last_good.get_as::<_, Vec<MagnetLink>>(&key) {
            return MagnetLookup {
                links: stale,
                sources: lookup.sources,
                failed: lookup.failed,
                cached: false,
                stale: true,
            };
        }
        lookup
    }

    pub async fn query_profile_async(&self, name: &str) -> ActressProfile {
        let query_key = normalize_name(name);
        let cache_key = (
            "profile",
            query_key.as_str(),
            self.latest_limit,
            self.top_limit,
        );
        if let Some(cached) = self.profile_cache.get_as::<_, ActressProfile>(&cache_key)
            && cached.found
        {
            return cached;
        }

        let db = self.search_cache.as_ref();
        let mut resolution: Option<Resolution> =
            self.resolution_cache.get_as::<_, Resolution>(&query_key);

        if let Some(db) = db {
            if let Some(payload) = db
                .get_profile(
                    &query_key,
                    self.latest_limit,
                    self.top_limit,
                    self.uncensored,
                )
                .await
                && payload
                    .get(CACHE_SCHEMA_PAYLOAD_KEY)
                    .and_then(Value::as_i64)
                    == Some(CACHE_SCHEMA_VERSION)
                && let Ok(mut profile) = serde_json::from_value::<ActressProfile>(payload)
            {
                profile.query = name.to_string();
                if let Ok(value) = serde_json::to_value(&profile) {
                    self.profile_cache.set(&cache_key, value, None, true);
                }
                return profile;
            }
            if resolution.is_none()
                && let Some(row) = db.get_resolution(&query_key).await
            {
                let star_name = row
                    .get("star_name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if !star_name.trim().is_empty() {
                    let star_id = row
                        .get("star_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let suggestions = parse_suggestions(row.get("suggestions"));
                    let matched_name = row
                        .get("matched_name")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let res = Resolution {
                        matched_name,
                        star: Some(StarInfo { star_name, star_id }),
                        suggestions,
                    };
                    if let Ok(value) = serde_json::to_value(&res) {
                        self.resolution_cache.set(&query_key, value, None, false);
                    }
                    resolution = Some(res);
                }
            }
            if let Some(res) = &resolution
                && let Some(star) = &res.star
                && !star.star_name.trim().is_empty()
                && let Some(payload) = db
                    .get_profile_by_star(
                        &star.star_name,
                        self.latest_limit,
                        self.top_limit,
                        self.uncensored,
                    )
                    .await
                && payload
                    .get(CACHE_SCHEMA_PAYLOAD_KEY)
                    .and_then(Value::as_i64)
                    == Some(CACHE_SCHEMA_VERSION)
                && let Ok(mut profile) = serde_json::from_value::<ActressProfile>(payload)
            {
                profile.query = name.to_string();
                if let Ok(value) = serde_json::to_value(&profile) {
                    self.profile_cache.set(&cache_key, value, None, true);
                }
                return profile;
            }
        }

        let (matched_name, star_opt, suggestions) = if let Some(res) = resolution {
            (res.matched_name, res.star, res.suggestions)
        } else {
            let (matched, mut star, suggestions) = self.resolver.resolve(name).await;
            if let Some(s) = &star
                && s.star_name.trim().is_empty()
            {
                star = None;
            }
            if let Some(db) = db
                && let Some(s) = &star
            {
                let _ = db
                    .set_resolution(
                        &query_key,
                        matched.as_deref(),
                        Some(&s.star_name),
                        Some(&s.star_id),
                        &suggestions,
                    )
                    .await;
            }
            if star.is_some() || !suggestions.is_empty() {
                let res = Resolution {
                    matched_name: matched.clone(),
                    star: star.clone(),
                    suggestions: suggestions.clone(),
                };
                if let Ok(value) = serde_json::to_value(&res) {
                    let ttl = if star.is_some() {
                        None
                    } else {
                        Some(SUGGESTION_CACHE_TTL)
                    };
                    self.resolution_cache.set(&query_key, value, ttl, false);
                }
            }
            (matched, star, suggestions)
        };

        let Some(star) = star_opt else {
            return ActressProfile::not_found(name, Some(suggestions));
        };
        let star_name = star.star_name;
        let star_id = star.star_id;
        let latest_limit = self.latest_limit.max(0) as usize;
        let top_limit = self.top_limit.max(0) as usize;

        let f_latest = async {
            let (code, ids) = self.javbus.get_new_ids_by_star_name(&star_name).await;
            if code == 200 && !ids.is_empty() {
                let sliced: Vec<String> = ids.into_iter().take(latest_limit).collect();
                self.javbus.build_latest_works(&sliced).await
            } else {
                Vec::new()
            }
        };
        let f_wiki = async {
            let wiki_page = self
                .wiki_svc
                .wiki_page_by_lang(&star_name, "ja", "zh")
                .await;
            let url = wiki_page.as_ref().map(|p| p.url.as_str()).unwrap_or("");
            let extra = self.wiki_svc.get_star_extra_info(url).await;
            (wiki_page, extra)
        };
        let f_javdb_works = self.javdb_scraper.get_actress_works(&star_name, top_limit);
        let f_avatar = self.javdb_scraper.search_actress(&star_name);
        let f_aliases = self.wiki_svc.wiki_aliases(&star_name);

        let (latest_result, wiki_result, javdb_result, avatar_result, aliases_result) =
            tokio::join!(f_latest, f_wiki, f_javdb_works, f_avatar, f_aliases);

        let mut latest_works_models: Vec<MergedWork> = latest_result
            .into_iter()
            .map(|w| MergedWork {
                id: w.id,
                title: w.title,
                date: w.date,
                img: w.img,
                url: w.url,
                magnets: Vec::new(),
            })
            .collect();
        latest_works_models.retain(|w| {
            !w.title.is_empty() || !w.img.is_empty() || (!w.date.is_empty() && w.date != "未知")
        });

        if !javdb_result.is_empty() {
            let mut by_id: HashMap<String, usize> = HashMap::new();
            for (idx, work) in latest_works_models.iter().enumerate() {
                if !work.id.is_empty() {
                    by_id.insert(work.id.to_lowercase(), idx);
                }
            }
            for work in javdb_result {
                let merged = MergedWork {
                    id: work.id,
                    title: work.title,
                    date: work.date,
                    img: work.img,
                    url: work.url,
                    magnets: Vec::new(),
                };
                if merged.id.is_empty() {
                    continue;
                }
                let key = merged.id.to_lowercase();
                if let Some(&idx) = by_id.get(&key) {
                    let current = &mut latest_works_models[idx];
                    if current.date.trim().is_empty() || current.date.trim() == "未知" {
                        current.date = merged.date;
                    }
                    current.title = {
                        let t = current.title.trim();
                        if t.is_empty() {
                            merged.title
                        } else {
                            t.to_string()
                        }
                    };
                    current.img = {
                        let t = current.img.trim();
                        if t.is_empty() {
                            merged.img
                        } else {
                            t.to_string()
                        }
                    };
                    current.url = {
                        let t = current.url.trim();
                        if t.is_empty() {
                            merged.url
                        } else {
                            t.to_string()
                        }
                    };
                } else {
                    let idx = latest_works_models.len();
                    by_id.insert(key, idx);
                    latest_works_models.push(merged);
                }
            }
        }
        latest_works_models.sort_by(|a, b| {
            let ka = if a.date.trim() == "未知" {
                ""
            } else {
                a.date.trim()
            };
            let kb = if b.date.trim() == "未知" {
                ""
            } else {
                b.date.trim()
            };
            kb.cmp(ka)
        });

        let mut avatar_url: Option<String> = None;
        let mut catalog_url: Option<String> = None;
        if let Some(avatar) = &avatar_result {
            avatar_url = Some(avatar.avatar.clone());
            catalog_url = Some(avatar.url.clone());
        }

        let excluded: HashSet<&str> = [
            name,
            star_name.as_str(),
            matched_name.as_deref().unwrap_or(""),
        ]
        .into_iter()
        .collect();
        let mut aliases: Vec<String> = Vec::new();
        let mut alias_seen: HashSet<String> = HashSet::new();
        for alias in aliases_result {
            if !alias.is_empty() && !excluded.contains(alias.as_str()) {
                let folded = alias.to_lowercase();
                if alias_seen.insert(folded) {
                    aliases.push(alias);
                }
            }
        }
        aliases.truncate(6);

        let mut work_count: Option<i64> = None;
        if let Some(avatar) = &avatar_result
            && let Some(count) = self.javdb_scraper.get_actor_work_count(&avatar.url).await
        {
            work_count = Some(count);
        }

        let (wiki_page, extra_info) = wiki_result;
        let wiki_title = wiki_page.as_ref().map(|p| p.title.clone());
        let wiki_url = wiki_page.as_ref().map(|p| p.url.clone());
        if !extra_info.aliases.is_empty() {
            let excluded_aliases: HashSet<String> = [
                name,
                star_name.as_str(),
                matched_name.as_deref().unwrap_or(""),
            ]
            .iter()
            .filter(|v| !v.is_empty())
            .map(|v| v.to_lowercase())
            .collect();
            let mut seen_aliases: HashSet<String> =
                aliases.iter().map(|v| v.to_lowercase()).collect();
            for alias in &extra_info.aliases {
                let cleaned = alias.trim();
                let folded = cleaned.to_lowercase();
                if !cleaned.is_empty()
                    && !excluded_aliases.contains(&folded)
                    && !seen_aliases.contains(&folded)
                {
                    aliases.push(cleaned.to_string());
                    seen_aliases.insert(folded);
                }
            }
            aliases.truncate(6);
        }

        let result = ActressProfile {
            found: true,
            query: name.to_string(),
            star_name: Some(star_name.clone()),
            star_id: Some(star_id),
            wiki_title,
            wiki_url,
            latest_works: Some(latest_works_models),
            suggestions: None,
            matched_name,
            extra_info: Some(extra_info),
            avatar_url,
            catalog_url,
            aliases,
            work_count,
        };
        if let Ok(value) = serde_json::to_value(&result) {
            self.profile_cache.set(&cache_key, value, None, true);
        }
        if let Some(db) = db
            && let Ok(mut dump) = serde_json::to_value(&result)
        {
            if let Some(obj) = dump.as_object_mut() {
                obj.insert(
                    CACHE_SCHEMA_PAYLOAD_KEY.to_string(),
                    Value::from(CACHE_SCHEMA_VERSION),
                );
            }
            let ttl = self.profile_cache.default_ttl;
            let _ = db
                .set_profile(
                    &query_key,
                    &star_name,
                    self.latest_limit,
                    self.top_limit,
                    self.uncensored,
                    &dump,
                    ttl,
                )
                .await;
            let _ = db
                .set_profile(
                    &star_name,
                    &star_name,
                    self.latest_limit,
                    self.top_limit,
                    self.uncensored,
                    &dump,
                    ttl,
                )
                .await;
        }
        result
    }

    pub async fn get_hot_star_rankings(&self, limit: usize, page: i64) -> Vec<ActorSearchResult> {
        self.rank_svc
            .get_hot_star_rankings(limit as i64, page)
            .await
    }

    pub fn get_rank_cache(&self, limit: usize, page: i64) -> Vec<ActorSearchResult> {
        let key = ("rank", limit as i64, page);
        self.rank_cache
            .get_as::<_, Vec<ActorSearchResult>>(&key)
            .unwrap_or_default()
    }

    /// Shared rank cache (hot ranking pages, rookie list, cached fallbacks).
    pub fn rank_cache(&self) -> &Arc<TtlCache> {
        &self.rank_cache
    }

    /// Shared magnet lookup cache keyed by `(av_id, limit, uncensored)`.
    pub fn magnet_cache(&self) -> &Arc<TtlCache> {
        &self.magnet_cache
    }

    pub async fn get_recent_debut_actresses(&self) -> Vec<RookieEntry> {
        self.rank_svc.get_recent_debut_actresses().await
    }

    pub fn start_rank_background_refresh(self: &Arc<Self>) {
        self.rank_svc.start_background_refresh();
    }

    pub fn stop_rank_background_refresh(&self) {
        self.rank_svc.stop_background_refresh();
    }

    pub fn flush_caches(&self) {
        let _guard = self.cache_flush_lock.lock();
        let schema_caches = self.schema_caches();
        if self.cache_schema_pending.load(Ordering::SeqCst) {
            let pending = migrate_cache_schema(&schema_caches, &self.profile_cache);
            self.cache_schema_pending.store(pending, Ordering::SeqCst);
        } else {
            for cache in schema_caches {
                cache.save(false);
            }
            self.profile_cache.save(false);
        }
        self.missav_cache.save(false);
        self.magnet_search.save_cache();
    }

    pub fn cache_stats(&self) -> Vec<(&'static str, CacheStats)> {
        vec![
            ("profile", self.profile_cache.stats()),
            ("av_meta", self.av_meta_cache.stats()),
            ("wiki", self.wiki_page_cache.stats()),
            ("rank", self.rank_cache.stats()),
            ("javdb", self.javdb_cache.stats()),
            ("missav", self.missav_cache.stats()),
            ("magnet", self.magnet_search.cache().stats()),
            ("magnet_stale", self.magnet_last_good.stats()),
            ("resolution", self.resolution_cache.stats()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn javdb_series_prefix_routes_only_prefixed_ids() {
        assert_eq!(javdb_series_id("javdb:rY2v"), Some("rY2v"));
        assert_eq!(javdb_series_id(" javdb:9xwV "), Some("9xwV"));
        assert_eq!(javdb_series_id("javdb:"), None);
        assert_eq!(javdb_series_id("javdb:  "), None);
        assert_eq!(javdb_series_id("S1"), None);
        assert_eq!(javdb_series_id("1234"), None);
        assert_eq!(javdb_series_id(""), None);
    }
}
