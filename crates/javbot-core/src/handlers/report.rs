use crate::app::AppState;
use crate::formatters::ui::TranslateFn;
use crate::handlers::common::make_translator;
use crate::models::FavoriteEntry;
use crate::util::html::escape_html;
use crate::util::quiet_hours;
use crate::util::timefmt;
use futures_util::future::join_all;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;

const MAX_CONCURRENT_QUERIES: usize = 5;
const REPORT_INTERVAL_SECONDS: i64 = 3 * 86400;
const REPORT_STAT_KEY: &str = "favorites_report_at";
const REPORT_MAX_FAVORITES: i64 = 50;

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn value_string(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(value)) => value.to_string(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn value_i64(row: &Value, key: &str) -> i64 {
    match row.get(key) {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_u64().map(|value| value as i64))
            .or_else(|| number.as_f64().map(|value| value as i64))
            .unwrap_or(0),
        Some(Value::String(text)) => text.trim().parse::<i64>().unwrap_or(0),
        Some(Value::Bool(value)) if *value => 1,
        _ => 0,
    }
}

pub fn build_report_text(rows: &[Value], t: TranslateFn<'_>, date_label: &str) -> String {
    let mut lines = vec![format!("<b>{}</b>", t("report_title", &[]))];
    if !date_label.is_empty() {
        lines.push(format!("📅 {}", escape_html(date_label)));
    }
    lines.push(String::new());
    if rows.is_empty() {
        lines.push(t("report_empty", &[]));
        return lines.join("\n");
    }

    for row in rows {
        let actress_name = value_string(row, "actress_name");
        lines.push(format!("👩 {}", escape_html(&actress_name)));
        let work_id = value_string(row, "work_id");
        if !work_id.is_empty() {
            let work_title = value_string(row, "work_title");
            lines.push(t(
                "report_latest",
                &[&escape_html(&work_id), &escape_html(&work_title)],
            ));
            let work_date = value_string(row, "work_date");
            if !work_date.is_empty() {
                lines.push(t("report_date", &[&escape_html(&work_date)]));
            }
            let magnet_count = value_i64(row, "magnet_count");
            if magnet_count > 0 {
                lines.push(t("report_resource_yes", &[&magnet_count.to_string()]));
            } else {
                lines.push(t("report_resource_no", &[]));
            }
        } else {
            lines.push(t("report_no_works", &[]));
        }
        lines.push(String::new());
    }
    lines.join("\n").trim_end().to_string()
}

async fn collect_actress_report(state: &Arc<AppState>, fav: &FavoriteEntry) -> Value {
    let actress_name = fav.actress_name.clone();
    if actress_name.is_empty() {
        return json!({ "actress_name": actress_name });
    }
    let profile = state.service.query_profile_async(&actress_name).await;
    if !profile.found {
        return json!({ "actress_name": actress_name });
    }
    let works = profile.latest_works.as_deref().unwrap_or(&[]);
    let Some(work) = works.first() else {
        return json!({ "actress_name": actress_name });
    };
    let meta = state.service.get_av_meta(&work.id).await;
    let magnet_count = meta.magnets.len() as i64;
    json!({
        "actress_name": actress_name,
        "work_id": work.id,
        "work_title": work.title,
        "work_date": work.date,
        "magnet_count": magnet_count,
    })
}

pub async fn check_and_send_report(state: &Arc<AppState>) {
    if !state.config.push_enabled_global {
        return;
    }
    let last_report_at = state.favorites.get_stat(REPORT_STAT_KEY).await;
    if let Some(last) = last_report_at
        && now_unix() - last < REPORT_INTERVAL_SECONDS
    {
        return;
    }
    if quiet_hours::quiet_now(&state.config, None) {
        tracing::debug!("安静时段，3 日报告顺延");
        return;
    }
    tracing::info!("开始生成 3 日收藏报告");
    let user_ids = state.favorites.get_users_with_favorites().await;
    if user_ids.is_empty() {
        return;
    }

    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_QUERIES));
    let futures = user_ids.into_iter().map(|user_id| {
        let state = Arc::clone(state);
        let semaphore = Arc::clone(&semaphore);
        async move {
            if !state.config.allowed_user_ids.is_empty()
                && !state.config.allowed_user_ids.contains(&user_id)
            {
                return 0usize;
            }
            let page = state
                .favorites
                .get_favorites(user_id, REPORT_MAX_FAVORITES, None)
                .await;
            let favorites = page.items;
            if favorites.is_empty() {
                return 0usize;
            }
            let mut rows: Vec<Value> = Vec::new();
            for fav in favorites {
                let _permit = semaphore.acquire().await;
                rows.push(collect_actress_report(&state, &fav).await);
            }
            let lang = state.favorites.get_user_language(user_id).await;
            let trans = make_translator(&state, &lang);
            let t: TranslateFn<'_> = &trans;
            let date_label = timefmt::now_str("%Y-%m-%d");
            let text = build_report_text(&rows, t, &date_label);
            match state
                .telegram
                .send_message(user_id, &text, Some("HTML"), None, true)
                .await
            {
                Ok(_) => rows.len(),
                Err(err) => {
                    tracing::error!("发送收藏报告给用户 {user_id} 失败: {err}");
                    0
                }
            }
        }
    });
    let results = join_all(futures).await;
    let total: usize = results.into_iter().sum();
    if total > 0 {
        tracing::info!("3 日收藏报告发送完成: {total} 行");
        state.favorites.set_stat(REPORT_STAT_KEY, now_unix()).await;
    }
}
