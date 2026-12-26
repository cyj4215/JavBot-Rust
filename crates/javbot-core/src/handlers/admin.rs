use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::ui::{join_blocks, rich_heading, rich_para, rich_title};
use crate::navigation::encode_nav;
use crate::telegram::{InlineKeyboardButton, InlineKeyboardMarkup, Message, Update};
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

    let mut blocks = vec![
        rich_title(&t("admin_title")),
        rich_para(&format!(
            "<b>{}</b>  {}",
            t("admin_uptime"),
            format_uptime(state)
        )),
    ];

    let mut cache_lines: Vec<String> = Vec::new();
    for (name, stats) in state.service.cache_stats() {
        cache_lines.push(format!(
            "{name}: {} 条 / 命中率 {:.0}%",
            stats.size,
            stats.hit_rate * 100.0
        ));
    }
    results_push_section(&mut blocks, &t, "admin_cache_hdr", &cache_lines);

    let mut perf_lines: Vec<String> = Vec::new();
    let perf_snap = perf::snapshot();
    if perf_snap.samples > 0 {
        perf_lines.push(tf(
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
            perf_lines.push(tf(
                "admin_perf_stage",
                &[&escape_html(action), &format!("{:.0}", action_stats.p95_ms)],
            ));
        }
    } else {
        perf_lines.push(t("admin_no_samples"));
    }
    let cover_stats = state.cover_cache.stats();
    let disk_mb = format!("{:.1} MB", cover_stats.disk_bytes as f64 / 1024.0 / 1024.0);
    perf_lines.push(tf(
        "admin_cover_cache",
        &[
            &cover_stats.memory_entries.to_string(),
            &cover_stats.disk_entries.to_string(),
            &disk_mb,
        ],
    ));
    results_push_section(&mut blocks, &t, "admin_perf_hdr", &perf_lines);

    let mut db_lines: Vec<String> = Vec::new();
    let db_ok = state.favorites.check_health().await;
    let db_status = if db_ok {
        t("admin_ok")
    } else {
        t("admin_fail")
    };
    db_lines.push(format!("SELECT 1: {db_status}"));

    let sc_stats = state.search_cache.get_stats().await;
    let name_resolutions = sc_stats.get("name_resolutions").copied().unwrap_or(0);
    let profile_cache = sc_stats.get("profile_cache").copied().unwrap_or(0);
    db_lines.push(format!(
        "搜索缓存: name_resolutions {name_resolutions} 条 / profile_cache {profile_cache} 条"
    ));
    results_push_section(&mut blocks, &t, "admin_database_hdr", &db_lines);

    let mut source_lines: Vec<String> = Vec::new();
    let snap = crate::health::source_snapshot();
    if snap.is_empty() {
        source_lines.push(t("admin_no_data"));
    }
    for src in snap {
        let status = match src.error {
            None => t("admin_ok"),
            Some(error) => format!("{} ({})", t("admin_fail"), escape_html(&error)),
        };
        source_lines.push(format!("{}: {status}", src.source));
    }
    results_push_section(&mut blocks, &t, "admin_sources_hdr", &source_lines);

    let callback_stats = state.callback.stats();
    let valid_entries = callback_stats
        .get("valid_entries")
        .and_then(|value| value.as_i64())
        .unwrap_or(0);
    results_push_section(
        &mut blocks,
        &t,
        "admin_callbacks_hdr",
        &[format!("{}: {valid_entries}", t("admin_callbacks_valid"))],
    );

    let mut log_lines: Vec<String> = Vec::new();
    let recent = crate::health::recent_errors(5);
    if recent.is_empty() {
        log_lines.push(t("admin_no_errors"));
    }
    for entry in recent {
        let short: String = entry.chars().take(300).collect();
        log_lines.push(format!("<code>{}</code>", escape_html(&short)));
    }
    results_push_section(&mut blocks, &t, "admin_logs_hdr", &log_lines);

    join_blocks(&blocks)
}

/// Append one health section: `<h4>` heading followed by a single `<p>` body
/// whose lines are joined with `<br>`.
fn results_push_section(
    blocks: &mut Vec<String>,
    t: &dyn Fn(&str) -> String,
    header_key: &str,
    lines: &[String],
) {
    if lines.is_empty() {
        return;
    }
    blocks.push(rich_heading(&t(header_key)));
    blocks.push(rich_para(&lines.join("<br>")));
}

pub async fn admin_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, _args: &[String]) {
    if msg.chat.chat_type != "private" {
        return;
    }
    let default_lang = state.service.i18n.default_lang().to_string();
    let Some(user) = update.effective_user() else {
        return;
    };
    let is_admin = state.config.admin_user_id == Some(user.id);
    if !is_admin {
        let text = state.service.i18n.t("admin_no_permission", &default_lang);
        let _ = state
            .activity
            .send_replace(
                &state.telegram,
                msg,
                user.id,
                SessionForm::Text,
                &text,
                None,
                None,
            )
            .await;
        return;
    }
    let result = collect_health_text(state).await;
    let keyboard = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        state.service.i18n.t("nav_menu", &default_lang),
        encode_nav("menu", &[]),
    )]]);
    if let Err(err) = state
        .activity
        .send_replace(
            &state.telegram,
            msg,
            user.id,
            SessionForm::Rich,
            &result,
            None,
            Some(&keyboard),
        )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn health_text_uses_rich_title_headings_paragraphs_and_no_shelf_tag() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = crate::config::BotConfig::test_default(
            dir.path().join("admin.db").to_string_lossy().into_owned(),
        );
        let state = crate::app::AppState::new_for_test(cfg).await.unwrap();
        let text = collect_health_text(&state).await;
        assert!(text.starts_with("<h3>健康状态</h3>"), "text={text}");
        assert!(!text.contains("〔"), "no shelf tag: {text}");
        assert!(!text.contains("〔 健康状态 〕"), "{text}");
        assert!(text.contains("<p><b>运行时长</b>  "), "text={text}");
        assert!(text.contains("<h4>SQLite</h4>"), "text={text}");
        assert!(
            text.contains("<p>SELECT 1: 正常<br>搜索缓存: "),
            "text={text}"
        );
        assert!(text.contains("<h4>回调存储</h4>"), "text={text}");
        assert!(text.contains("有效条目: "), "text={text}");
        assert!(text.contains("<h4>最近错误</h4>"), "text={text}");
        assert!(text.contains("<p>无错误</p>"), "text={text}");
        // Block tags are only separated by blank lines; no stray raw newline merges fields.
        let stripped = text
            .replace("</p>\n\n", "")
            .replace("</h4>\n\n", "")
            .replace("</h3>\n\n", "");
        assert!(
            !stripped.contains('\n'),
            "unexpected raw newline inside a block: {text}"
        );
    }
}
