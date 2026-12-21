use super::Database;
use chrono::{Duration, Utc};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const RESOLUTION_TTL: i64 = 30 * 24 * 3600;
pub const DEFAULT_PROFILE_TTL: i64 = 1800;

fn expires_at(ttl: i64) -> String {
    (Utc::now() + Duration::seconds(ttl))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

#[derive(Clone)]
pub struct SearchCacheManager {
    pub db: Database,
}

impl SearchCacheManager {
    pub fn new(path: impl Into<std::path::PathBuf>) -> Self {
        Self {
            db: Database::new(path),
        }
    }

    pub async fn create(path: impl Into<std::path::PathBuf>) -> rusqlite::Result<Self> {
        let manager = Self::new(path);
        manager.db.initialize()?;
        let _ = manager
            .db
            .run(|conn| {
                conn.execute(
                    "DELETE FROM name_resolutions WHERE star_name IS NULL OR TRIM(star_name) = ''",
                    [],
                )
            })
            .await;
        Ok(manager)
    }

    pub async fn get_resolution(&self, query_key: &str) -> Option<Value> {
        let key = query_key.to_string();
        let db = self.db.clone();
        let result = db
            .run(move |conn| {
                let mut stmt = conn.prepare(
                    "SELECT matched_name, star_name, star_id, suggestions FROM name_resolutions WHERE query_key = ? AND expires_at > CURRENT_TIMESTAMP",
                )?;
                let mut rows = stmt.query([key])?;
                if let Some(row) = rows.next()? {
                    let matched: Option<String> = row.get(0)?;
                    let star_name: Option<String> = row.get(1)?;
                    let star_id: Option<String> = row.get(2)?;
                    let suggestions: Option<String> = row.get(3)?;
                    Ok(Some((matched, star_name, star_id, suggestions)))
                } else {
                    Ok(None)
                }
            })
            .await
            .ok()
            .flatten();
        let (matched, star_name, star_id, suggestions) = result?;
        let star_name = star_name?;
        if star_name.trim().is_empty() {
            return None;
        }
        let suggestions_value: Vec<String> = suggestions
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Some(json!({
            "matched_name": matched,
            "star_name": star_name,
            "star_id": star_id.unwrap_or_default(),
            "suggestions": suggestions_value,
        }))
    }

    pub async fn set_resolution(
        &self,
        query_key: &str,
        matched_name: Option<&str>,
        star_name: Option<&str>,
        star_id: Option<&str>,
        suggestions: &[String],
    ) -> bool {
        let Some(star_name) = star_name.filter(|s| !s.trim().is_empty()) else {
            return false;
        };
        let params = (
            query_key.to_string(),
            matched_name.map(|s| s.to_string()),
            star_name.to_string(),
            star_id.map(|s| s.to_string()),
            serde_json::to_string(suggestions).unwrap_or_else(|_| "[]".to_string()),
            expires_at(RESOLUTION_TTL),
        );
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                r#"
                INSERT INTO name_resolutions
                    (query_key, matched_name, star_name, star_id, suggestions, expires_at)
                VALUES (?, ?, ?, ?, ?, ?)
                ON CONFLICT (query_key) DO UPDATE SET
                    matched_name = excluded.matched_name,
                    star_name = excluded.star_name,
                    star_id = excluded.star_id,
                    suggestions = excluded.suggestions,
                    expires_at = excluded.expires_at,
                    updated_at = CURRENT_TIMESTAMP
                "#,
                rusqlite::params![params.0, params.1, params.2, params.3, params.4, params.5],
            )
        })
        .await
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    async fn get_profile_payload(&self, sql: &'static str, params: Vec<Value>) -> Option<Value> {
        let db = self.db.clone();
        let result = db
            .run(move |conn| {
                let mut stmt = conn.prepare(sql)?;
                let values: Vec<rusqlite::types::Value> = params
                    .into_iter()
                    .map(|v| match v {
                        Value::String(s) => rusqlite::types::Value::Text(s),
                        Value::Number(n) => n
                            .as_i64()
                            .map(rusqlite::types::Value::Integer)
                            .unwrap_or_else(|| {
                                rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0))
                            }),
                        Value::Null => rusqlite::types::Value::Null,
                        _ => rusqlite::types::Value::Text(v.to_string()),
                    })
                    .collect();
                let mut rows = stmt.query(rusqlite::params_from_iter(values))?;
                if let Some(row) = rows.next()? {
                    let profile: String = row.get(0)?;
                    Ok(Some(profile))
                } else {
                    Ok(None)
                }
            })
            .await
            .ok()
            .flatten();
        let text = result?;
        serde_json::from_str(&text).ok()
    }

    pub async fn get_profile(
        &self,
        query_key: &str,
        latest_limit: i64,
        top_limit: i64,
        uncensored: bool,
    ) -> Option<Value> {
        self.get_profile_payload(
            "SELECT profile FROM profile_cache WHERE query_key = ? AND latest_limit = ? AND top_limit = ? AND uncensored = ? AND expires_at > CURRENT_TIMESTAMP",
            vec![
                json!(query_key),
                json!(latest_limit),
                json!(top_limit),
                json!(if uncensored { 1 } else { 0 }),
            ],
        )
        .await
    }

    pub async fn get_profile_by_star(
        &self,
        star_name: &str,
        latest_limit: i64,
        top_limit: i64,
        uncensored: bool,
    ) -> Option<Value> {
        self.get_profile_payload(
            "SELECT profile FROM profile_cache WHERE star_name = ? AND latest_limit = ? AND top_limit = ? AND uncensored = ? AND expires_at > CURRENT_TIMESTAMP ORDER BY updated_at DESC LIMIT 1",
            vec![
                json!(star_name),
                json!(latest_limit),
                json!(top_limit),
                json!(if uncensored { 1 } else { 0 }),
            ],
        )
        .await
    }

    pub async fn set_profile(
        &self,
        query_key: &str,
        star_name: &str,
        latest_limit: i64,
        top_limit: i64,
        uncensored: bool,
        profile: &Value,
        ttl: i64,
    ) -> bool {
        let profile_text = serde_json::to_string(profile).unwrap_or_else(|_| "{}".to_string());
        let params = (
            query_key.to_string(),
            star_name.to_string(),
            latest_limit,
            top_limit,
            if uncensored { 1 } else { 0 },
            profile_text,
            expires_at(ttl),
        );
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                r#"
                INSERT INTO profile_cache
                    (query_key, star_name, latest_limit, top_limit, uncensored, profile, expires_at)
                VALUES (?, ?, ?, ?, ?, ?, ?)
                ON CONFLICT (query_key) DO UPDATE SET
                    star_name = excluded.star_name,
                    latest_limit = excluded.latest_limit,
                    top_limit = excluded.top_limit,
                    uncensored = excluded.uncensored,
                    profile = excluded.profile,
                    expires_at = excluded.expires_at,
                    updated_at = CURRENT_TIMESTAMP
                "#,
                rusqlite::params![
                    params.0, params.1, params.2, params.3, params.4, params.5, params.6
                ],
            )
        })
        .await
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    pub async fn cleanup_expired(&self) -> i64 {
        let db = self.db.clone();
        db.run(|conn| {
            let mut total = 0i64;
            total += conn.execute(
                "DELETE FROM name_resolutions WHERE expires_at <= CURRENT_TIMESTAMP",
                [],
            )? as i64;
            total += conn.execute(
                "DELETE FROM profile_cache WHERE expires_at <= CURRENT_TIMESTAMP",
                [],
            )? as i64;
            Ok(total)
        })
        .await
        .unwrap_or(0)
    }

    pub async fn get_stats(&self) -> HashMap<String, i64> {
        let db = self.db.clone();
        let row = db
            .run(|conn| {
                conn.query_row(
                    "SELECT (SELECT COUNT(*) FROM name_resolutions), (SELECT COUNT(*) FROM profile_cache)",
                    [],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
                )
            })
            .await
            .unwrap_or((0, 0));
        let mut map = HashMap::new();
        map.insert("name_resolutions".to_string(), row.0);
        map.insert("profile_cache".to_string(), row.1);
        map
    }
}
