use crate::app::AppState;
use crate::telegram::{Message, Update};
use crate::util::html::escape_html;
use crate::util::perf;
use std::cmp::Ordering;
use std::sync::Arc;

fn format_uptime(state: &Arc<AppState>) -> String {
    let secs = state.start_time.elapsed().as_secs() as i64;
    let days = secs / 86400;
    let rem = secs % 86400;
    let hours = rem / 3600;
    let minutes = (rem % 3600) / 60;
    format!("{days}天 {hours}小时 {minutes}分")
}

async fn collect_health_text(state: &Arc<AppState>) -> String {
    let lang = "zh_CN";
    let t = |key: &str| state.service.i18n.t(key, lang);
    let tf = |key: &str, args: &[&str]| state.service.i18n.tf(key, lang, args);

    let mut lines = vec![format!("<b>🩺 {}</b>", t("admin_title")), String::new()];
    lines.push(format!("⏱ {}：{}", t("admin_uptime"), format_uptime(state)));

    lines.push(String::new());
    lines.push(format!("<b>📦 {}</b>", t("admin_cache_hdr")));
    for (name, stats) in state.service.cache_stats() {
        lines.push(format!(
            "{name}: {} 条 / 命中率 {:.0}%",
            stats.size,
            stats.hit_rate * 100.0
        ));
    }

    lines.push(String::new());
    lines.push(format!("<b>⚡ {}</b>", t("admin_perf_hdr")));
    let perf_snap = perf::snapshot();
    if perf_snap.samples > 0 {
        lines.push(tf(
            "admin_perf_line",
            &[
                &perf_snap.samples.to_string(),
                &format!("{:.0}", perf_snap.p50_ms),
                &format!("{:.0}", perf_snap.p95_ms),
                &perf_snap.slow.to_string(),
            ],
        ));
        let mut actions: Vec<(&String, &perf::ActionStats)> = perf_snap.by_action.iter().collect();
        actions.sort_by(|a, b| {
            b.1.p95_ms
                .partial_cmp(&a.1.p95_ms)
                .unwrap_or(Ordering::Equal)
        });
        for (action, action_stats) in actions.into_iter().take(3) {
            lines.push(tf(
                "admin_perf_stage",
                &[&escape_html(action), &format!("{:.0}", action_stats.p95_ms)],
            ));
        }
    } else {
        lines.push(t("admin_no_samples"));
    }
    let cover_stats = state.cover_cache.stats();
    let disk_mb = format!("{:.1} MB", cover_stats.disk_bytes as f64 / 1024.0 / 1024.0);
    lines.push(tf(
        "admin_cover_cache",
        &[
            &cover_stats.memory_entries.to_string(),
            &cover_stats.disk_entries.to_string(),
            &disk_mb,
        ],
    ));

    lines.push(String::new());
    lines.push(format!("<b>🗄 {}</b>", t("admin_database_hdr")));
    let db_ok = state.favorites.check_health().await;
    let db_status = if db_ok {
        t("admin_ok")
    } else {
        t("admin_fail")
    };
    lines.push(format!("SELECT 1: {db_status}"));

    let sc_stats = state.search_cache.get_stats().await;
    let name_resolutions = sc_stats.get("name_resolutions").copied().unwrap_or(0);
    let profile_cache = sc_stats.get("profile_cache").copied().unwrap_or(0);
    lines.push(format!(
        "搜索缓存: name_resolutions {name_resolutions} 条 / profile_cache {profile_cache} 条"
    ));

    lines.push(String::new());
    lines.push(format!("<b>🌐 {}</b>", t("admin_sources_hdr")));
    let snap = crate::health::source_snapshot();
    if snap.is_empty() {
        lines.push(t("admin_no_data"));
    }
    for src in snap {
        let status = match src.error {
            None => t("admin_ok"),
            Some(error) => format!("{} ({})", t("admin_fail"), escape_html(&error)),
        };
        lines.push(format!("{}: {status}", src.source));
    }

    lines.push(String::new());
    lines.push(format!("<b>🔐 {}</b>", t("admin_callbacks_hdr")));
    let callback_stats = state.callback.stats();
    let valid_entries = callback_stats
        .get("valid_entries")
        .and_then(|value| value.as_i64())
        .unwrap_or(0);
    lines.push(format!("{}: {valid_entries}", t("admin_callbacks_valid")));

    lines.push(String::new());
    lines.push(format!("<b>⚠️ {}</b>", t("admin_logs_hdr")));
    let recent = crate::health::recent_errors(5);
    if recent.is_empty() {
        lines.push(t("admin_no_errors"));
    }
    for entry in recent {
        let short: String = entry.chars().take(300).collect();
        lines.push(format!("<code>{}</code>", escape_html(&short)));
    }

    lines.join("\n")
}

pub async fn admin_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, _args: &[String]) {
    let default_lang = state.service.i18n.default_lang().to_string();
    let is_admin = update
        .effective_user()
        .map(|user| state.config.admin_user_id == Some(user.id))
        .unwrap_or(false);
    if !is_admin {
        let text = state.service.i18n.t("admin_no_permission", &default_lang);
        let _ = state
            .telegram
            .send_message(msg.chat.id, &text, None, None, true)
            .await;
        return;
    }
    let result = collect_health_text(state).await;
    if let Err(err) = state
        .telegram
        .send_message(msg.chat.id, &result, Some("HTML"), None, true)
        .await
    {
        tracing::error!("admin health check send failed: {err}");
        let error_text = state.service.i18n.t("error_generic", &default_lang);
        let _ = state
            .telegram
            .send_message(msg.chat.id, &error_text, None, None, true)
            .await;
    }
}
