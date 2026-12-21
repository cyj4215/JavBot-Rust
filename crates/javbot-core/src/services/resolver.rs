use crate::models::StarInfo;
use crate::services::name_match::NameMatchService;
use crate::services::sources::javbus::JavBusClient;
use crate::services::sources::missav::MissavService;
use crate::services::sources::wiki::WikiService;
use std::collections::HashSet;
use std::sync::Arc;

/// Name resolution: candidates -> find_star -> wiki aliases -> fuzzy fallback -> missav.
pub struct ProfileResolver {
    name_match: Arc<NameMatchService>,
    wiki: Arc<WikiService>,
    javbus: Arc<JavBusClient>,
    missav: Option<Arc<MissavService>>,
}

impl ProfileResolver {
    pub fn new(
        name_match: Arc<NameMatchService>,
        wiki: Arc<WikiService>,
        javbus: Arc<JavBusClient>,
        missav: Option<Arc<MissavService>>,
    ) -> Self {
        Self {
            name_match,
            wiki,
            javbus,
            missav,
        }
    }

    pub async fn resolve(&self, name: &str) -> (Option<String>, Option<StarInfo>, Vec<String>) {
        let mut candidates = self.name_match.name_candidates(name);
        let (mut matched_name, mut star) =
            self.name_match.find_star(&self.javbus, &candidates).await;

        if star.is_none() {
            let snapshot = candidates.clone();
            for cand in snapshot {
                for alias in self.wiki.wiki_aliases(&cand).await {
                    if !candidates.contains(&alias) {
                        candidates.push(alias);
                    }
                }
            }
            let (m2, s2) = self.name_match.find_star(&self.javbus, &candidates).await;
            matched_name = m2;
            star = s2;
        }

        let mut suggestions: Vec<String> = Vec::new();
        if star.is_none() {
            let mut seen: HashSet<String> = HashSet::new();
            for cand in candidates.iter().take(4) {
                let (code, names) = self.javbus.fuzzy_search_stars(cand).await;
                if code != 200 || names.is_empty() {
                    continue;
                }
                for n in names {
                    if seen.insert(n.clone()) {
                        suggestions.push(n);
                    }
                    if suggestions.len() >= 10 {
                        break;
                    }
                }
                if suggestions.len() >= 10 {
                    break;
                }
            }
        }

        // javbus empty -> missav (javbus mirror) actress fallback, so /s is not javbus-only
        if star.is_none()
            && suggestions.is_empty()
            && let Some(missav) = &self.missav
            && let Some(fallback_name) = missav.search_actress(name).await
            && !fallback_name.is_empty()
        {
            star = Some(StarInfo {
                star_name: fallback_name,
                star_id: String::new(),
            });
        }

        (matched_name, star, suggestions)
    }
}
