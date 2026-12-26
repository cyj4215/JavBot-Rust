use super::Database;
use crate::models::{FavoriteEntry, MergedWork, PUSH_LEASE_SECONDS, PushDelivery};
use chrono::{Duration, Utc};
use parking_lot::Mutex;
use rusqlite::{params, params_from_iter, types::Value as SqlValue};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub const QUERY_DEDUP_WINDOW: i64 = 86_400;

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, Default)]
pub struct FavoritePage {
    pub items: Vec<FavoriteEntry>,
    pub next_cursor: Option<(String, i64)>,
    pub total: i64,
}

/// Local-only search fields of a favorite, read from the stored snapshot
/// (`actress_data.extra_info` or a flat object) without any network lookup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FavoriteSearchMeta {
    pub aliases: Vec<String>,
    pub nickname: String,
}

/// Extract aliases and nickname from a favorite's stored `actress_data` snapshot.
pub fn favorite_search_meta(actress_data: Option<&Value>) -> FavoriteSearchMeta {
    let Some(map) = actress_data.and_then(|value| match value.get("extra_info") {
        Some(extra) if extra.is_object() => extra.as_object(),
        _ => value.as_object(),
    }) else {
        return FavoriteSearchMeta::default();
    };
    let aliases = map
        .get("aliases")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let nickname = map
        .get("nickname")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    FavoriteSearchMeta { aliases, nickname }
}

#[derive(Debug, Clone)]
pub struct QueryRecord {
    pub actress_name: String,
    pub query_time: String,
}

#[derive(Debug, Clone, Default)]
pub struct PushSettings {
    pub push_enabled: bool,
    pub push_mode: String,
    pub last_check: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PendingMagnet {
    pub user_id: i64,
    pub av_id: String,
    pub actress_name: String,
    pub work: Option<Value>,
    pub first_seen: f64,
    pub last_checked: f64,
    pub attempts: i64,
}

#[derive(Debug, Clone)]
pub struct SeriesSubscription {
    pub user_id: i64,
    pub series_id: String,
    pub series_name: String,
}

pub struct FavoritesManager {
    pub db: Database,
    language_cache: Mutex<HashMap<i64, String>>,
}

impl FavoritesManager {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            db: Database::new(path),
            language_cache: Mutex::new(HashMap::new()),
        }
    }

    pub async fn create(path: impl Into<PathBuf>) -> rusqlite::Result<Self> {
        let manager = Self::new(path);
        manager.db.initialize()?;
        Ok(manager)
    }

    // ----- user management -----
    pub async fn sync_user(
        &self,
        user_id: i64,
        username: Option<&str>,
        first_name: Option<&str>,
        last_name: Option<&str>,
    ) -> bool {
        let username = username.map(|s| s.to_string());
        let first_name = first_name.map(|s| s.to_string());
        let last_name = last_name.map(|s| s.to_string());
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                r#"
                INSERT INTO users (user_id, username, first_name, last_name)
                VALUES (?, ?, ?, ?)
                ON CONFLICT (user_id) DO UPDATE SET
                    username = COALESCE(excluded.username, users.username),
                    first_name = COALESCE(excluded.first_name, users.first_name),
                    last_name = COALESCE(excluded.last_name, users.last_name)
                "#,
                params![user_id, username, first_name, last_name],
            )
        })
        .await
        .map(|n| n > 0 || true)
        .unwrap_or_else(|e| {
            tracing::error!("同步用户信息失败: {e}");
            false
        })
    }

    // ----- favorites CRUD -----
    pub async fn add_favorite(
        &self,
        user_id: i64,
        actress_name: &str,
        actress_id: Option<&str>,
        actress_data: Option<&Value>,
    ) -> bool {
        let _ = self.sync_user(user_id, None, None, None).await;
        let extra_json = actress_data
            .and_then(|d| d.get("extra_info"))
            .filter(|v| !v.is_null())
            .map(|v| serde_json::json!({"extra_info": v}).to_string());
        let user_id_c = user_id;
        let actress_name = actress_name.to_string();
        let actress_id = actress_id.map(|s| s.to_string());
        let db = self.db.clone();
        let result = db
            .run(move |conn| {
                conn.execute(
                    r#"
                    INSERT INTO favorites (user_id, actress_name, actress_id, actress_data)
                    VALUES (?, ?, ?, ?)
                    ON CONFLICT (user_id, actress_name) DO UPDATE SET
                        actress_id = COALESCE(excluded.actress_id, favorites.actress_id),
                        actress_data = COALESCE(excluded.actress_data, favorites.actress_data)
                    "#,
                    params![user_id_c, actress_name, actress_id, extra_json],
                )
            })
            .await;
        match result {
            Ok(_) => true,
            Err(e) => {
                tracing::error!("添加收藏失败: {e}");
                false
            }
        }
    }

    pub async fn remove_favorite(&self, user_id: i64, actress_name: &str) -> bool {
        let actress_name = actress_name.to_string();
        let db = self.db.clone();
        let result = db
            .run(move |conn| {
                let affected = conn.execute(
                    "DELETE FROM favorites WHERE user_id = ? AND actress_name = ?",
                    params![user_id, actress_name],
                )?;
                if affected > 0 {
                    conn.execute(
                        "DELETE FROM push_magnet_pending WHERE user_id = ? AND actress_name = ?",
                        params![user_id, actress_name],
                    )?;
                }
                Ok(affected)
            })
            .await;
        match result {
            Ok(n) => n > 0,
            Err(e) => {
                tracing::error!("移除收藏失败: {e}");
                false
            }
        }
    }

    pub async fn get_favorites(
        &self,
        user_id: i64,
        limit: i64,
        cursor: Option<(String, i64)>,
    ) -> FavoritePage {
        // `limit <= 0` means "no limit" (SQLite `LIMIT -1`) so complete lists
        // (favorites index, local search, favlist, undo) are never truncated.
        let limit = if limit <= 0 { -1 } else { limit };
        let (where_sql, params_vec): (&str, Vec<SqlValue>) =
            if let Some((created_at, row_id)) = cursor {
                (
                    "WHERE user_id = ? AND (created_at < ? OR (created_at = ? AND id < ?))",
                    vec![
                        SqlValue::Integer(user_id),
                        SqlValue::Text(created_at.clone()),
                        SqlValue::Text(created_at),
                        SqlValue::Integer(row_id),
                    ],
                )
            } else {
                ("WHERE user_id = ?", vec![SqlValue::Integer(user_id)])
            };
        let db = self.db.clone();
        let where_owned = where_sql.to_string();
        let params_count = params_vec.clone();
        let params_rows = params_vec.clone();
        let result = db
            .run(move |conn| {
                let count: i64 = conn.query_row(
                    &format!("SELECT COUNT(*) FROM favorites {where_owned}"),
                    params_from_iter(params_count.iter().cloned()),
                    |row| row.get(0),
                )?;
                let sql = format!(
                    "SELECT id, actress_name, actress_id, actress_data, created_at FROM favorites {where_owned} ORDER BY created_at DESC, id DESC LIMIT ?"
                );
                let mut all_params = params_rows;
                all_params.push(SqlValue::Integer(limit));
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt.query_map(params_from_iter(all_params.iter().cloned()), |row| {
                    let id: i64 = row.get(0)?;
                    let actress_name: String = row.get(1)?;
                    let actress_id: Option<String> = row.get(2)?;
                    let actress_data: Option<String> = row.get(3)?;
                    let created_at: Option<String> = row.get(4)?;
                    Ok((id, actress_name, actress_id, actress_data, created_at))
                })?;
                let mut items = Vec::new();
                for row in rows {
                    let (id, actress_name, actress_id, actress_data, created_at) = row?;
                    let data_val = actress_data
                        .as_deref()
                        .and_then(|s| serde_json::from_str::<Value>(s).ok());
                    items.push(FavoriteEntry {
                        id: Some(id),
                        actress_name,
                        created_at,
                        last_query_at: String::new(),
                        push_enabled: true,
                        actress_id,
                        actress_data: data_val,
                    });
                }
                Ok((count, items))
            })
            .await;
        match result {
            Ok((total, items)) => {
                let next_cursor = if limit > 0 && items.len() as i64 == limit {
                    items
                        .last()
                        .and_then(|last| last.created_at.clone().zip(last.id))
                } else {
                    None
                };
                FavoritePage {
                    items,
                    next_cursor,
                    total,
                }
            }
            Err(e) => {
                tracing::error!("获取收藏列表失败: {e}");
                FavoritePage::default()
            }
        }
    }

    /// Every favorite of a user (no 200-row cap), in the same `created_at DESC, id DESC`
    /// order as `get_favorites`, with the exact total count.
    pub async fn get_all_favorites(&self, user_id: i64) -> FavoritePage {
        self.get_favorites(user_id, -1, None).await
    }

    pub async fn is_favorite(&self, user_id: i64, actress_name: &str) -> bool {
        let actress_name = actress_name.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            let mut stmt =
                conn.prepare("SELECT 1 FROM favorites WHERE user_id = ? AND actress_name = ?")?;
            let mut rows = stmt.query(params![user_id, actress_name])?;
            Ok(rows.next()?.is_some())
        })
        .await
        .unwrap_or_else(|e| {
            tracing::error!("检查收藏状态失败: {e}");
            false
        })
    }

    // ----- favorite queries -----
    pub async fn record_favorite_query(&self, user_id: i64, actress_name: &str) -> bool {
        let window_start = (Utc::now() - Duration::seconds(QUERY_DEDUP_WINDOW))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        let actress_name = actress_name.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                r#"
                INSERT INTO favorite_queries (user_id, actress_name)
                SELECT ?, ?
                WHERE NOT EXISTS (
                    SELECT 1 FROM favorite_queries
                    WHERE user_id = ? AND actress_name = ? AND query_time > ?
                )
                "#,
                params![user_id, actress_name, user_id, actress_name, window_start],
            )
        })
        .await
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    pub async fn get_recent_favorite_queries(&self, user_id: i64, limit: i64) -> Vec<QueryRecord> {
        let db = self.db.clone();
        db.run(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT actress_name, query_time FROM favorite_queries WHERE user_id = ? ORDER BY query_time DESC LIMIT ?",
            )?;
            let rows = stmt.query_map(params![user_id, limit], |row| {
                Ok(QueryRecord {
                    actress_name: row.get(0)?,
                    query_time: row.get(1)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap_or_else(|e| {
            tracing::error!("获取查询记录失败: {e}");
            Vec::new()
        })
    }

    pub async fn get_last_query_time_map(&self, user_id: i64) -> HashMap<String, String> {
        let db = self.db.clone();
        let rows = db
            .run(move |conn| {
                let mut stmt = conn.prepare(
                    r#"
                    SELECT f.actress_name, MAX(fq.query_time) AS last_query
                    FROM favorites f
                    LEFT JOIN favorite_queries fq
                        ON fq.user_id = f.user_id AND fq.actress_name = f.actress_name
                    WHERE f.user_id = ?
                    GROUP BY f.actress_name
                    "#,
                )?;
                let rows = stmt.query_map(params![user_id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .unwrap_or_else(|e| {
                tracing::error!("获取查询时间失败: {e}");
                Vec::new()
            });
        rows.into_iter()
            .map(|(name, ts)| {
                let val = ts
                    .filter(|v| !v.is_empty())
                    .map(|v| v.chars().take(16).collect::<String>())
                    .unwrap_or_default();
                (name, val)
            })
            .collect()
    }

    // ----- works tracking -----
    pub async fn is_work_seen(&self, user_id: i64, av_id: &str) -> bool {
        let av_id = av_id.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            let mut stmt =
                conn.prepare("SELECT 1 FROM user_seen_works WHERE user_id = ? AND av_id = ?")?;
            let mut rows = stmt.query(params![user_id, av_id])?;
            Ok(rows.next()?.is_some())
        })
        .await
        .unwrap_or(false)
    }

    // ----- push outbox -----
    pub async fn enqueue_push_work(
        &self,
        user_id: i64,
        av_id: &str,
        source_type: &str,
        source_id: &str,
        mode: &str,
        work: Option<&MergedWork>,
    ) -> bool {
        if av_id.is_empty() {
            return false;
        }
        let snapshot = work.and_then(|w| serde_json::to_string(w).ok());
        let av_id = av_id.to_string();
        let source_type = source_type.to_string();
        let source_id = source_id.to_string();
        let mode = mode.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            let tx = conn.transaction()?;
            let inserted = tx.execute(
                r#"
                INSERT INTO push_outbox (user_id, av_id, work, push_mode, enqueued_at)
                SELECT ?, ?, ?, COALESCE(
                    (SELECT push_mode FROM user_push_settings WHERE user_id = ?), ?
                ), ?
                WHERE NOT EXISTS (
                    SELECT 1 FROM user_seen_works WHERE user_id = ? AND av_id = ?
                )
                ON CONFLICT (user_id, av_id) DO NOTHING
                "#,
                params![user_id, av_id, snapshot, user_id, mode, now_ts(), user_id, av_id],
            )?;
            tx.execute(
                r#"
                INSERT INTO push_outbox_sources (outbox_id, source_type, source_id)
                SELECT id, ?, ? FROM push_outbox WHERE user_id = ? AND av_id = ?
                ON CONFLICT (outbox_id, source_type, source_id) DO NOTHING
                "#,
                params![source_type, source_id, user_id, av_id],
            )?;
            if inserted == 0
                && let Some(snapshot) = snapshot {
                    tx.execute(
                        "UPDATE push_outbox SET work = ? WHERE user_id = ? AND av_id = ? AND work IS NULL",
                        params![snapshot, user_id, av_id],
                    )?;
                }
            tx.commit()?;
            Ok(inserted > 0)
        })
        .await
        .unwrap_or_else(|e| {
            tracing::error!("入队推送失败: {e}");
            false
        })
    }

    pub async fn release_push_digests(&self, after_age: Option<i64>) -> () {
        let cutoff = after_age.map(|age| now_ts() - age as f64);
        let db = self.db.clone();
        let result = db
            .run(move |conn| {
                conn.execute(
                    r#"
                    UPDATE push_outbox SET digest_released = 1
                    WHERE digest_released = 0 AND permanently_failed = 0
                      AND (?1 IS NULL OR enqueued_at <= ?1)
                      AND EXISTS (
                        SELECT 1 FROM user_push_settings settings
                        WHERE settings.user_id = push_outbox.user_id
                          AND settings.push_enabled = 1 AND settings.push_mode = 'digest'
                      )
                    "#,
                    params![cutoff],
                )
            })
            .await;
        if let Err(e) = result {
            tracing::error!("释放摘要队列失败: {e}");
        }
    }

    pub async fn claim_push_outbox(
        &self,
        now: Option<f64>,
        lease_seconds: f64,
        allowed_user_ids: Option<&HashSet<i64>>,
        digest_enabled: bool,
    ) -> Vec<PushDelivery> {
        let db = self.db.clone();
        let allowed: Vec<i64> = allowed_user_ids
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let claim_ts = now.unwrap_or_else(now_ts);
        let lease_seconds = if lease_seconds <= 0.0 {
            PUSH_LEASE_SECONDS as f64
        } else {
            lease_seconds
        };
        let result = db
            .run(move |conn| {
                let tx = conn.transaction()?;
                let allowed_sql = if allowed.is_empty() {
                    String::new()
                } else {
                    let placeholders = vec!["?"; allowed.len()].join(", ");
                    format!("AND work.user_id IN ({placeholders})")
                };
                let sql = format!(
                    r#"
                    WITH sources AS (
                        SELECT work.*, source.source_type, source.source_id,
                            COALESCE(favorite.actress_name, series.series_name) AS source_name,
                            COALESCE(settings.push_mode, 'instant') AS current_mode,
                            ROW_NUMBER() OVER (
                                PARTITION BY work.id ORDER BY source.source_type, source.source_id
                            ) AS source_rank
                        FROM push_outbox work
                        JOIN push_outbox_sources source ON source.outbox_id = work.id
                        LEFT JOIN user_push_settings settings ON settings.user_id = work.user_id
                        LEFT JOIN push_rate_limits rate_limit ON rate_limit.user_id = work.user_id
                        LEFT JOIN favorites favorite
                            ON source.source_type = 'favorite' AND favorite.user_id = work.user_id
                                AND favorite.actress_name = source.source_id
                        LEFT JOIN user_series_subscriptions series
                            ON source.source_type = 'series' AND series.user_id = work.user_id
                                AND series.series_id = source.source_id
                        WHERE work.permanently_failed = 0 AND work.next_attempt_at <= ?
                          AND work.lease_expires_at <= ?
                          AND COALESCE(rate_limit.retry_after_until, 0) <= ?
                          AND COALESCE(settings.push_enabled, 1) = 1
                          AND NOT EXISTS (
                              SELECT 1 FROM user_seen_works seen
                              WHERE seen.user_id = work.user_id AND seen.av_id = work.av_id
                          )
                          AND (
                              (current_mode = 'instant' AND (series.id IS NOT NULL OR favorite.id IS NOT NULL))
                              OR (
                                  ? AND work.digest_released = 1 AND current_mode = 'digest'
                                  AND (favorite.id IS NOT NULL OR series.id IS NOT NULL)
                              )
                          )
                          {allowed_sql}
                    ), eligible AS (
                        SELECT *, ROW_NUMBER() OVER (
                            PARTITION BY user_id, source_name COLLATE NOCASE
                            ORDER BY next_attempt_at, id
                        ) AS actress_rank
                        FROM sources WHERE source_rank = 1
                    ), first AS (
                        SELECT user_id FROM eligible ORDER BY next_attempt_at, id LIMIT 1
                    )
                    SELECT eligible.* FROM eligible JOIN first USING (user_id)
                    WHERE current_mode = 'instant' OR actress_rank <= ?
                    ORDER BY next_attempt_at,
                        CASE WHEN current_mode = 'digest' THEN actress_rank ELSE 0 END, id
                    LIMIT ?
                    "#
                );
                let mut sql_params: Vec<SqlValue> = vec![
                    SqlValue::Real(claim_ts),
                    SqlValue::Real(claim_ts),
                    SqlValue::Real(claim_ts),
                    SqlValue::Integer(if digest_enabled { 1 } else { 0 }),
                ];
                sql_params.extend(allowed.iter().map(|id| SqlValue::Integer(*id)));
                sql_params.push(SqlValue::Integer(crate::models::DIGEST_WORKS_PER_ACTRESS));
                sql_params.push(SqlValue::Integer(crate::models::DIGEST_WORKS_PER_MESSAGE as i64));
                let mut stmt = tx.prepare(&sql)?;
                let rows = stmt
                    .query_map(params_from_iter(sql_params.iter().cloned()), |row| {
                        let id: i64 = row.get("id")?;
                        let user_id: i64 = row.get("user_id")?;
                        let av_id: String = row.get("av_id")?;
                        let work: Option<String> = row.get("work")?;
                        let mode: String = row.get("current_mode")?;
                        let attempts: i64 = row.get("attempts")?;
                        let source_type: String = row.get("source_type")?;
                        let source_id: String = row.get("source_id")?;
                        let source_name: Option<String> = row.get("source_name")?;
                        Ok((
                            id,
                            user_id,
                            av_id,
                            work,
                            mode,
                            attempts,
                            source_type,
                            source_id,
                            source_name.unwrap_or_default(),
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                drop(stmt);
                if rows.is_empty() {
                    tx.commit()?;
                    return Ok(Vec::new());
                }
                let is_instant = rows[0].4 == "instant";
                let rows = if is_instant { rows.into_iter().take(1).collect() } else { rows };
                let token = Uuid::new_v4().simple().to_string();
                let mut deliveries = Vec::new();
                for (id, user_id, av_id, work, mode, attempts, source_type, source_id, source_name) in rows {
                    tx.execute(
                        "UPDATE push_outbox SET lease_token = ?, lease_expires_at = ?, push_mode = ? WHERE id = ?",
                        params![token, claim_ts + lease_seconds, mode, id],
                    )?;
                    let work_val = work.and_then(|w| serde_json::from_str::<MergedWork>(&w).ok());
                    deliveries.push(PushDelivery {
                        outbox_id: id,
                        user_id,
                        av_id,
                        source_type,
                        source_id,
                        source_name,
                        work: work_val,
                        mode,
                        attempts,
                        lease_token: token.clone(),
                    });
                }
                tx.commit()?;
                Ok(deliveries)
            })
            .await;
        match result {
            Ok(items) => items,
            Err(e) => {
                tracing::error!("领取推送队列失败: {e}");
                Vec::new()
            }
        }
    }

    pub async fn are_push_deliveries_current(&self, deliveries: &[PushDelivery]) -> bool {
        if deliveries.is_empty() {
            return false;
        }
        let first = deliveries[0].clone();
        let deliveries_vec: Vec<PushDelivery> = deliveries.to_vec();
        let db = self.db.clone();
        let checked_at = now_ts();
        let result = db
            .run(move |conn| {
                let claimed_rows = vec!["(?, ?, ?)"; deliveries_vec.len()].join(", ");
                let sql = format!(
                    r#"
                    WITH claimed(id, source_type, source_id) AS (VALUES {claimed_rows})
                    SELECT COUNT(*) AS count FROM claimed
                    JOIN push_outbox work ON work.id = claimed.id
                    LEFT JOIN user_push_settings settings ON settings.user_id = work.user_id
                    LEFT JOIN push_rate_limits rate_limit ON rate_limit.user_id = work.user_id
                    WHERE work.lease_token = ? AND work.lease_expires_at > ?
                      AND COALESCE(rate_limit.retry_after_until, 0) <= ?
                      AND COALESCE(settings.push_enabled, 1) = 1
                      AND COALESCE(settings.push_mode, 'instant') = ?
                      AND (settings.push_mode IS NOT 'digest' OR work.digest_released = 1)
                      AND (
                          (claimed.source_type = 'favorite' AND EXISTS (
                              SELECT 1 FROM favorites WHERE user_id = work.user_id AND actress_name = claimed.source_id
                          ))
                          OR (claimed.source_type = 'series' AND EXISTS (
                              SELECT 1 FROM user_series_subscriptions
                              WHERE user_id = work.user_id AND series_id = claimed.source_id
                          ))
                      )
                    "#
                );
                let mut params_vec: Vec<SqlValue> = Vec::new();
                for item in &deliveries_vec {
                    params_vec.push(SqlValue::Integer(item.outbox_id));
                    params_vec.push(SqlValue::Text(item.source_type.clone()));
                    params_vec.push(SqlValue::Text(item.source_id.clone()));
                }
                params_vec.push(SqlValue::Text(first.lease_token.clone()));
                params_vec.push(SqlValue::Real(checked_at));
                params_vec.push(SqlValue::Real(checked_at));
                params_vec.push(SqlValue::Text(first.mode.clone()));
                let count: i64 = conn.query_row(
                    &sql,
                    params_from_iter(params_vec),
                    |row| row.get(0),
                )?;
                Ok(count == deliveries_vec.len() as i64)
            })
            .await;
        result.unwrap_or(false)
    }

    pub async fn confirm_push_delivery(
        &self,
        deliveries: &[PushDelivery],
        now: Option<f64>,
    ) -> bool {
        let deliveries_vec: Vec<PushDelivery> = deliveries.to_vec();
        let db = self.db.clone();
        let confirmed_at = now.unwrap_or_else(now_ts);
        db.run(move |conn| {
            let tx = conn.transaction()?;
            for item in &deliveries_vec {
                let deleted = tx.execute(
                    "DELETE FROM push_outbox WHERE id = ? AND lease_token = ? AND lease_expires_at > ?",
                    params![item.outbox_id, item.lease_token, confirmed_at],
                )?;
                if deleted == 0 {
                    tx.rollback()?;
                    return Ok(false);
                }
                tx.execute(
                    "INSERT INTO user_seen_works (user_id, av_id, actress_name) VALUES (?, ?, ?) ON CONFLICT (user_id, av_id) DO NOTHING",
                    params![item.user_id, item.av_id, item.source_name],
                )?;
            }
            tx.commit()?;
            Ok(true)
        })
        .await
        .unwrap_or(false)
    }

    pub async fn retry_push_delivery(
        &self,
        deliveries: &[PushDelivery],
        error: &str,
        delay: Option<f64>,
        rate_limited: bool,
        permanent: bool,
        now: Option<f64>,
    ) -> bool {
        if deliveries.is_empty() {
            return false;
        }
        let deliveries_vec: Vec<PushDelivery> = deliveries.to_vec();
        let error = error.to_string();
        let db = self.db.clone();
        let failed_at = now.unwrap_or_else(now_ts);
        db.run(move |conn| {
            let tx = conn.transaction()?;
            for item in &deliveries_vec {
                let backoff = delay.unwrap_or_else(|| {
                    let exp = item.attempts.min(7) as i32;
                    (3600.0_f64).min(30.0 * 2_f64.powi(exp))
                });
                let updated = tx.execute(
                    r#"
                    UPDATE push_outbox SET lease_token = NULL, lease_expires_at = 0,
                        attempts = attempts + 1, next_attempt_at = ?, last_error = ?,
                        permanently_failed = ?
                    WHERE id = ? AND lease_token = ? AND lease_expires_at > ?
                    "#,
                    params![
                        failed_at + backoff,
                        error,
                        if permanent { 1 } else { 0 },
                        item.outbox_id,
                        item.lease_token,
                        failed_at
                    ],
                )?;
                if updated == 0 {
                    tx.rollback()?;
                    return Ok(false);
                }
            }
            if rate_limited && let Some(delay) = delay {
                tx.execute(
                    r#"
                        INSERT INTO push_rate_limits (user_id, retry_after_until) VALUES (?, ?)
                        ON CONFLICT (user_id) DO UPDATE SET retry_after_until = MAX(
                            push_rate_limits.retry_after_until, excluded.retry_after_until
                        )
                        "#,
                    params![deliveries_vec[0].user_id, failed_at + delay],
                )?;
            }
            tx.commit()?;
            Ok(true)
        })
        .await
        .unwrap_or(false)
    }

    pub async fn release_push_delivery(&self, deliveries: &[PushDelivery]) {
        let deliveries_vec: Vec<PushDelivery> = deliveries.to_vec();
        let db = self.db.clone();
        let released_at = now_ts();
        let _ = db
            .run(move |conn| {
                let tx = conn.transaction()?;
                for item in &deliveries_vec {
                    tx.execute(
                        "UPDATE push_outbox SET lease_token = NULL, lease_expires_at = 0 WHERE id = ? AND lease_token = ? AND lease_expires_at > ?",
                        params![item.outbox_id, item.lease_token, released_at],
                    )?;
                }
                tx.commit()?;
                Ok(())
            })
            .await;
    }

    // ----- pending magnets -----
    pub async fn add_pending_magnet(
        &self,
        user_id: i64,
        av_id: &str,
        actress_name: &str,
        work: Option<&MergedWork>,
        now: Option<f64>,
    ) -> bool {
        if av_id.is_empty() {
            return false;
        }
        let snapshot = work.and_then(|w| serde_json::to_string(w).ok());
        let av_id = av_id.to_string();
        let actress_name = actress_name.to_string();
        let seen_at = now.unwrap_or_else(now_ts);
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                r#"
                INSERT INTO push_magnet_pending (user_id, av_id, actress_name, work, first_seen, last_checked)
                VALUES (?, ?, ?, ?, ?, 0)
                ON CONFLICT (user_id, av_id) DO UPDATE SET
                    actress_name = excluded.actress_name,
                    work = COALESCE(excluded.work, push_magnet_pending.work)
                "#,
                params![user_id, av_id, actress_name, snapshot, seen_at],
            )
        })
        .await
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    pub async fn get_pending_magnets(&self, limit: i64) -> Vec<PendingMagnet> {
        let db = self.db.clone();
        db.run(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT user_id, av_id, actress_name, work, first_seen, last_checked, attempts FROM push_magnet_pending ORDER BY first_seen, user_id, av_id LIMIT ?",
            )?;
            let rows = stmt.query_map(params![limit.max(1)], |row| {
                let work: Option<String> = row.get(3)?;
                Ok(PendingMagnet {
                    user_id: row.get(0)?,
                    av_id: row.get(1)?,
                    actress_name: row.get(2)?,
                    work: work.and_then(|w| serde_json::from_str(&w).ok()),
                    first_seen: row.get(4)?,
                    last_checked: row.get(5)?,
                    attempts: row.get(6)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn touch_pending_magnet(&self, user_id: i64, av_id: &str, now: Option<f64>) {
        let av_id = av_id.to_string();
        let checked_at = now.unwrap_or_else(now_ts);
        let db = self.db.clone();
        let _ = db
            .run(move |conn| {
                conn.execute(
                    "UPDATE push_magnet_pending SET last_checked = ?, attempts = attempts + 1 WHERE user_id = ? AND av_id = ?",
                    params![checked_at, user_id, av_id],
                )
            })
            .await;
    }

    pub async fn delete_pending_magnet(&self, user_id: i64, av_id: &str) -> bool {
        let av_id = av_id.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                "DELETE FROM push_magnet_pending WHERE user_id = ? AND av_id = ?",
                params![user_id, av_id],
            )
        })
        .await
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    pub async fn cleanup_pending_magnets(&self, ttl_seconds: i64, now: Option<f64>) -> usize {
        let cutoff = now.unwrap_or_else(now_ts) - ttl_seconds.max(0) as f64;
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                "DELETE FROM push_magnet_pending WHERE first_seen < ?",
                params![cutoff],
            )
        })
        .await
        .unwrap_or(0)
    }

    pub async fn prune_pending_magnets(
        &self,
        user_id: i64,
        actress_name: &str,
        latest_ids: &HashSet<String>,
    ) -> usize {
        let actress_name = actress_name.to_string();
        let ids: Vec<String> = latest_ids.iter().cloned().collect();
        let db = self.db.clone();

        db
            .run(move |conn| {
                let rows = {
                    let mut stmt = conn.prepare(
                        "SELECT av_id FROM push_magnet_pending WHERE user_id = ? AND actress_name = ?",
                    )?;
                    let rows = stmt.query_map(params![user_id, actress_name], |row| row.get::<_, String>(0))?;
                    rows.collect::<rusqlite::Result<Vec<_>>>()?
                };
                let mut removed = 0;
                for av_id in rows {
                    if !ids.iter().any(|id| id.eq_ignore_ascii_case(&av_id)) {
                        removed += conn.execute(
                            "DELETE FROM push_magnet_pending WHERE user_id = ? AND actress_name = ? AND av_id = ?",
                            params![user_id, actress_name, av_id],
                        ).unwrap_or(0);
                    }
                }
                Ok(removed)
            })
            .await
            .unwrap_or(0)
    }

    // ----- series subscriptions -----
    pub async fn subscribe_series(&self, user_id: i64, series_id: &str, series_name: &str) -> bool {
        let _ = self.sync_user(user_id, None, None, None).await;
        let series_id = series_id.to_string();
        let series_name = series_name.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                r#"
                INSERT INTO user_series_subscriptions (user_id, series_id, series_name)
                VALUES (?, ?, ?)
                ON CONFLICT (user_id, series_id) DO UPDATE SET series_name = excluded.series_name
                "#,
                params![user_id, series_id, series_name],
            )
        })
        .await
        .map(|n| n > 0 || true)
        .unwrap_or(false)
    }

    pub async fn unsubscribe_series(&self, user_id: i64, series_id: &str) -> bool {
        let series_id = series_id.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                "DELETE FROM user_series_subscriptions WHERE user_id = ? AND series_id = ?",
                params![user_id, series_id],
            )
        })
        .await
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    pub async fn is_series_subscribed(&self, user_id: i64, series_id: &str) -> bool {
        let series_id = series_id.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT 1 FROM user_series_subscriptions WHERE user_id = ? AND series_id = ?",
            )?;
            let mut rows = stmt.query(params![user_id, series_id])?;
            Ok(rows.next()?.is_some())
        })
        .await
        .unwrap_or(false)
    }

    pub async fn get_all_series_subscriptions(&self) -> Vec<SeriesSubscription> {
        let db = self.db.clone();
        db.run(move |conn| {
            let mut stmt = conn
                .prepare("SELECT user_id, series_id, series_name FROM user_series_subscriptions")?;
            let rows = stmt.query_map([], |row| {
                Ok(SeriesSubscription {
                    user_id: row.get(0)?,
                    series_id: row.get(1)?,
                    series_name: row.get(2)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn get_series_subscriptions(&self, user_id: i64) -> Vec<SeriesSubscription> {
        let db = self.db.clone();
        db.run(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT user_id, series_id, series_name FROM user_series_subscriptions WHERE user_id = ? ORDER BY series_id",
            )?;
            let rows = stmt.query_map([user_id], |row| {
                Ok(SeriesSubscription {
                    user_id: row.get(0)?,
                    series_id: row.get(1)?,
                    series_name: row.get(2)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap_or_default()
    }

    // ----- export -----
    pub async fn export_favorites(&self, user_id: i64) -> Option<String> {
        let page = self.get_all_favorites(user_id).await;
        if page.items.is_empty() {
            return None;
        }
        serde_json::to_string_pretty(&page.items).ok()
    }

    // ----- push settings -----
    pub async fn get_push_settings(&self, user_id: i64) -> PushSettings {
        let db = self.db.clone();
        let row = db
            .run(move |conn| {
                let mut stmt = conn.prepare(
                    "SELECT push_enabled, push_mode, last_check FROM user_push_settings WHERE user_id = ?",
                )?;
                let mut rows = stmt.query(params![user_id])?;
                if let Some(row) = rows.next()? {
                    Ok(Some((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    )))
                } else {
                    Ok(None)
                }
            })
            .await
            .ok()
            .flatten();
        match row {
            Some((enabled, mode, last_check)) => PushSettings {
                push_enabled: enabled != 0,
                push_mode: mode,
                last_check,
            },
            None => PushSettings {
                push_enabled: true,
                push_mode: "instant".to_string(),
                last_check: None,
            },
        }
    }

    pub async fn set_push_mode(&self, user_id: i64, mode: &str) -> bool {
        if !matches!(mode, "instant" | "digest" | "off") {
            tracing::warn!("非法 push_mode: {mode}");
            return false;
        }
        let mode_owned = mode.to_string();
        let db = self.db.clone();
        let result = db
            .run(move |conn| {
                let tx = conn.transaction()?;
                tx.execute(
                    r#"
                    INSERT INTO user_push_settings (user_id, push_enabled, push_mode, last_check)
                    VALUES (?, ?, ?, CURRENT_TIMESTAMP)
                    ON CONFLICT (user_id) DO UPDATE SET
                        push_mode = excluded.push_mode,
                        push_enabled = excluded.push_enabled
                    "#,
                    params![user_id, if mode_owned != "off" { 1 } else { 0 }, mode_owned.as_str()],
                )?;
                tx.execute(
                    "UPDATE push_outbox SET push_mode = ?, digest_released = 0 WHERE user_id = ? AND push_mode <> ?",
                    params![mode_owned.as_str(), user_id, mode_owned.as_str()],
                )?;
                tx.commit()?;
                Ok(())
            })
            .await;
        result.is_ok()
    }

    pub async fn update_last_check(&self, user_id: i64) -> bool {
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                r#"
                INSERT INTO user_push_settings (user_id, push_enabled, last_check)
                VALUES (?, 1, CURRENT_TIMESTAMP)
                ON CONFLICT (user_id) DO UPDATE SET last_check = CURRENT_TIMESTAMP
                "#,
                params![user_id],
            )
        })
        .await
        .is_ok()
    }

    pub async fn get_users_with_push_enabled(&self) -> Vec<i64> {
        let db = self.db.clone();
        db.run(move |conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT DISTINCT f.user_id
                FROM favorites f
                LEFT JOIN user_push_settings ups ON f.user_id = ups.user_id
                WHERE ups.user_id IS NULL OR (ups.push_enabled = 1 AND ups.push_mode <> 'off')
                "#,
            )?;
            let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn get_users_with_favorites(&self) -> Vec<i64> {
        let db = self.db.clone();
        db.run(move |conn| {
            let mut stmt = conn.prepare("SELECT DISTINCT user_id FROM favorites")?;
            let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap_or_default()
    }

    // ----- usage statistics -----
    pub async fn increment_stat(&self, stat_key: &str, amount: i64) -> bool {
        let stat_key = stat_key.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                r#"
                INSERT INTO tracking_stats (stat_key, stat_value) VALUES (?, ?)
                ON CONFLICT (stat_key) DO UPDATE SET
                    stat_value = tracking_stats.stat_value + excluded.stat_value,
                    updated_at = CURRENT_TIMESTAMP
                "#,
                params![stat_key, amount],
            )
        })
        .await
        .is_ok()
    }

    pub async fn set_stat(&self, stat_key: &str, value: i64) -> bool {
        let stat_key = stat_key.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            conn.execute(
                r#"
                INSERT INTO tracking_stats (stat_key, stat_value) VALUES (?, ?)
                ON CONFLICT (stat_key) DO UPDATE SET
                    stat_value = excluded.stat_value,
                    updated_at = CURRENT_TIMESTAMP
                "#,
                params![stat_key, value],
            )
        })
        .await
        .is_ok()
    }

    pub async fn get_stat(&self, stat_key: &str) -> Option<i64> {
        let stat_key = stat_key.to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            let mut stmt =
                conn.prepare("SELECT stat_value FROM tracking_stats WHERE stat_key = ?")?;
            let mut rows = stmt.query(params![stat_key])?;
            if let Some(row) = rows.next()? {
                Ok(row.get::<_, Option<i64>>(0)?)
            } else {
                Ok(None)
            }
        })
        .await
        .ok()
        .flatten()
    }

    pub async fn get_all_stats(&self) -> HashMap<String, i64> {
        let db = self.db.clone();
        let rows = db
            .run(move |conn| {
                let mut stmt = conn.prepare("SELECT stat_key, stat_value FROM tracking_stats")?;
                let rows = stmt.query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .unwrap_or_default();
        rows.into_iter().map(|(k, v)| (k, v.unwrap_or(0))).collect()
    }

    // ----- user settings -----
    pub async fn get_user_language(&self, user_id: i64) -> String {
        if let Some(cached) = self.language_cache.lock().get(&user_id).cloned() {
            return cached;
        }
        let db = self.db.clone();
        let row = db
            .run(move |conn| {
                let mut stmt =
                    conn.prepare("SELECT language FROM user_settings WHERE user_id = ?")?;
                let mut rows = stmt.query(params![user_id])?;
                if let Some(row) = rows.next()? {
                    Ok(row.get::<_, Option<String>>(0)?)
                } else {
                    Ok(None)
                }
            })
            .await
            .ok()
            .flatten();
        match row {
            Some(lang) if !lang.is_empty() => {
                self.language_cache.lock().insert(user_id, lang.clone());
                lang
            }
            _ => "zh_CN".to_string(),
        }
    }

    pub async fn peek_user_language(&self, user_id: i64) -> Option<String> {
        if let Some(cached) = self.language_cache.lock().get(&user_id).cloned() {
            return Some(cached);
        }
        let db = self.db.clone();
        let row = db
            .run(move |conn| {
                let mut stmt =
                    conn.prepare("SELECT language FROM user_settings WHERE user_id = ?")?;
                let mut rows = stmt.query(params![user_id])?;
                if let Some(row) = rows.next()? {
                    Ok(row.get::<_, Option<String>>(0)?)
                } else {
                    Ok(None)
                }
            })
            .await
            .ok()
            .flatten()
            .filter(|s| !s.is_empty());
        if let Some(lang) = &row {
            self.language_cache.lock().insert(user_id, lang.clone());
        }
        row
    }

    pub async fn set_user_language_if_absent(&self, user_id: i64, language: &str) -> String {
        let _ = self.sync_user(user_id, None, None, None).await;
        let language = language.to_string();
        let language_for_db = language.clone();
        let db = self.db.clone();
        let result = db
            .run(move |conn| {
                conn.execute(
                    r#"
                    INSERT INTO user_settings (user_id, language) VALUES (?, ?)
                    ON CONFLICT (user_id) DO UPDATE SET
                        language = COALESCE(user_settings.language, excluded.language)
                    "#,
                    params![user_id, language_for_db],
                )?;
                let mut stmt =
                    conn.prepare("SELECT language FROM user_settings WHERE user_id = ?")?;
                let mut rows = stmt.query(params![user_id])?;
                if let Some(row) = rows.next()? {
                    Ok(row.get::<_, Option<String>>(0)?)
                } else {
                    Ok(None)
                }
            })
            .await;
        match result {
            Ok(Some(lang)) if !lang.trim().is_empty() => {
                self.language_cache.lock().insert(user_id, lang.clone());
                lang
            }
            _ => {
                self.language_cache.lock().insert(user_id, language.clone());
                language
            }
        }
    }

    pub async fn set_user_language(&self, user_id: i64, language: &str) -> bool {
        let _ = self.sync_user(user_id, None, None, None).await;
        let language = language.to_string();
        let language_for_db = language.clone();
        let db = self.db.clone();
        let result = db
            .run(move |conn| {
                conn.execute(
                    r#"
                    INSERT INTO user_settings (user_id, language) VALUES (?, ?)
                    ON CONFLICT (user_id) DO UPDATE SET
                        language = excluded.language, updated_at = CURRENT_TIMESTAMP
                    "#,
                    params![user_id, language_for_db],
                )
            })
            .await;
        if result.is_ok() {
            self.language_cache.lock().insert(user_id, language);
            true
        } else {
            false
        }
    }

    // ----- cleanup -----
    pub async fn cleanup_old_data(&self, days: i64) -> (usize, usize, usize) {
        let now = Utc::now();
        let cutoff_queries = (now - Duration::days(days))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        let cutoff_works = (now - Duration::days(days * 2))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        let db = self.db.clone();
        db.run(move |conn| {
            let tx = conn.transaction()?;
            let q = tx.execute(
                "DELETE FROM favorite_queries WHERE query_time < ?",
                params![cutoff_queries],
            )?;
            let w = tx.execute(
                "DELETE FROM actress_works WHERE created_at < ?",
                params![cutoff_works],
            )?;
            let s = tx.execute(
                "DELETE FROM user_seen_works WHERE created_at < ?",
                params![cutoff_works],
            )?;
            tx.commit()?;
            Ok((q, w, s))
        })
        .await
        .unwrap_or_else(|e| {
            tracing::error!("清理过期数据失败: {e}");
            (0, 0, 0)
        })
    }

    pub async fn optimize_database(&self) {
        let db = self.db.clone();
        let _ = db.run(|conn| conn.execute_batch("PRAGMA optimize")).await;
    }

    pub async fn check_health(&self) -> bool {
        let db = self.db.clone();
        db.run(|conn| {
            let _: Option<i64> = conn
                .query_row("SELECT 1 FROM users LIMIT 1", [], |row| row.get(0))
                .ok();
            Ok(true)
        })
        .await
        .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_manager() -> (tempfile::TempDir, FavoritesManager) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("favorites.sqlite3");
        let manager = FavoritesManager::create(path).await.unwrap();
        (dir, manager)
    }

    fn work(id: &str) -> MergedWork {
        MergedWork {
            id: id.to_string(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn digest_claims_series_only_outbox_rows() {
        let (_dir, manager) = test_manager().await;
        let user_id = 42;
        assert!(manager.sync_user(user_id, None, None, None).await);
        assert!(manager.set_push_mode(user_id, "digest").await);
        assert!(
            manager
                .subscribe_series(user_id, "javdb:series-1", "Series One")
                .await
        );
        let queued = manager
            .enqueue_push_work(
                user_id,
                "SER-001",
                "series",
                "javdb:series-1",
                "digest",
                Some(&work("SER-001")),
            )
            .await;
        assert!(queued);
        manager.release_push_digests(None).await;

        let deliveries = manager
            .claim_push_outbox(Some(2_000_000.0), 120.0, None, true)
            .await;
        assert_eq!(deliveries.len(), 1);
        let delivery = &deliveries[0];
        assert_eq!(delivery.user_id, user_id);
        assert_eq!(delivery.av_id, "SER-001");
        assert_eq!(delivery.source_type, "series");
        assert_eq!(delivery.source_id, "javdb:series-1");
        assert_eq!(delivery.source_name, "Series One");
        assert_eq!(delivery.mode, "digest");
        assert_eq!(
            delivery.work.as_ref().map(|work| work.id.as_str()),
            Some("SER-001")
        );
    }

    #[tokio::test]
    async fn digest_dedupes_favorite_and_series_source_for_same_work() {
        let (_dir, manager) = test_manager().await;
        let user_id = 43;
        assert!(manager.sync_user(user_id, None, None, None).await);
        assert!(manager.set_push_mode(user_id, "digest").await);
        assert!(manager.add_favorite(user_id, "Actress A", None, None).await);
        assert!(
            manager
                .subscribe_series(user_id, "javdb:series-2", "Series Two")
                .await
        );
        let queued_favorite = manager
            .enqueue_push_work(
                user_id,
                "DUP-001",
                "favorite",
                "Actress A",
                "digest",
                Some(&work("DUP-001")),
            )
            .await;
        assert!(queued_favorite);
        // The second enqueue adds a series source to the same outbox row.
        let queued_series = manager
            .enqueue_push_work(
                user_id,
                "DUP-001",
                "series",
                "javdb:series-2",
                "digest",
                Some(&work("DUP-001")),
            )
            .await;
        assert!(!queued_series);
        manager.release_push_digests(None).await;

        let deliveries = manager
            .claim_push_outbox(Some(2_000_000.0), 120.0, None, true)
            .await;
        assert_eq!(deliveries.len(), 1);
        let delivery = &deliveries[0];
        assert_eq!(delivery.user_id, user_id);
        assert_eq!(delivery.av_id, "DUP-001");
        assert_eq!(delivery.source_type, "favorite");
        assert_eq!(delivery.source_id, "Actress A");
        assert_eq!(delivery.source_name, "Actress A");
        assert_eq!(delivery.mode, "digest");
    }

    #[tokio::test]
    async fn all_favorites_returns_every_row_beyond_200_with_exact_total() {
        let (_dir, manager) = test_manager().await;
        let user_id = 44;
        assert!(manager.sync_user(user_id, None, None, None).await);
        for idx in 0..215 {
            assert!(
                manager
                    .add_favorite(
                        user_id,
                        &format!("Actress {idx:03}"),
                        None,
                        Some(&serde_json::json!({
                            "extra_info": {
                                "aliases": [format!("Alias {idx:03}")],
                                "nickname": format!("Nick {idx:03}"),
                            }
                        })),
                    )
                    .await
            );
        }
        // Other users' favorites never leak into the page.
        assert!(manager.add_favorite(45, "Other", None, None).await);

        // The default cap still applies to explicit limits.
        let limited = manager.get_favorites(user_id, 200, None).await;
        assert_eq!(limited.items.len(), 200);
        assert_eq!(limited.total, 215);
        assert!(limited.next_cursor.is_some());

        // limit <= 0 is unlimited: full list + exact total, no cursor.
        let all = manager.get_favorites(user_id, 0, None).await;
        assert_eq!(all.items.len(), 215);
        assert_eq!(all.total, 215);
        assert!(all.items.iter().all(|item| item.actress_name != "Other"));

        let all = manager.get_all_favorites(user_id).await;
        assert_eq!(all.items.len(), 215);
        assert_eq!(all.total, 215);
        assert_eq!(all.next_cursor, None);
        let names: HashSet<&str> = all
            .items
            .iter()
            .map(|item| item.actress_name.as_str())
            .collect();
        assert!(names.contains("Actress 214"));
        assert!(names.contains("Actress 200"));
        let meta = favorite_search_meta(
            all.items
                .iter()
                .find(|item| item.actress_name == "Actress 214")
                .and_then(|item| item.actress_data.as_ref()),
        );
        assert_eq!(meta.aliases, vec!["Alias 214".to_string()]);
        assert_eq!(meta.nickname, "Nick 214");

        // Export is no longer capped at 1000 either.
        let exported = manager.export_favorites(user_id).await.unwrap();
        let parsed: Vec<Value> = serde_json::from_str(&exported).unwrap();
        assert_eq!(parsed.len(), 215);
    }

    #[test]
    fn search_meta_reads_wrapped_and_flat_snapshots() {
        let wrapped = serde_json::json!({
            "extra_info": {"aliases": ["A", "  ", 3], "nickname": " Nick "}
        });
        assert_eq!(
            favorite_search_meta(Some(&wrapped)),
            FavoriteSearchMeta {
                aliases: vec!["A".to_string()],
                nickname: "Nick".to_string(),
            }
        );
        let flat = serde_json::json!({"aliases": ["B"], "nickname": "Flat"});
        assert_eq!(
            favorite_search_meta(Some(&flat)),
            FavoriteSearchMeta {
                aliases: vec!["B".to_string()],
                nickname: "Flat".to_string(),
            }
        );
        assert_eq!(favorite_search_meta(None), FavoriteSearchMeta::default());
        assert_eq!(
            favorite_search_meta(Some(&serde_json::json!("text"))),
            FavoriteSearchMeta::default()
        );
    }
}
