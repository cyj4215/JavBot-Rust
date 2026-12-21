use crate::app::AppState;
use crate::handlers::common::{lang_for_update, make_translator};
use crate::telegram::{Message, Update};
use std::sync::Arc;

const STAT_KEYS: &[(&str, &str)] = &[
    ("total_searches", "stat_total_searches"),
    ("total_profiles_viewed", "stat_profiles_viewed"),
    ("total_magnet_searches", "stat_magnet_searches"),
    ("total_favorites_added", "stat_favorites_added"),
    ("total_favorites_removed", "stat_favorites_removed"),
];

pub async fn stats_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, _args: &[String]) {
    let lang = lang_for_update(state, update).await;
    let stats = state.favorites.get_all_stats().await;
    if stats.is_empty() {
        let trans = make_translator(state, &lang);
        let text = (trans)("stats_empty", &[]);
        let _ = state
            .telegram
            .send_message(msg.chat.id, &text, None, None, true)
            .await;
        return;
    }
    let trans = make_translator(state, &lang);
    let t = &trans;
    let mut lines = vec![
        format!("<b>📊 {}</b>", t("stats_title", &[])),
        String::new(),
    ];
    for (stat_key, label_key) in STAT_KEYS {
        let value = stats.get(*stat_key).copied().unwrap_or(0);
        lines.push(format!("{}: <code>{value}</code>", t(label_key, &[])));
    }
    let text = lines.join("\n");
    if let Err(err) = state
        .telegram
        .send_message(msg.chat.id, &text, Some("HTML"), None, true)
        .await
    {
        tracing::error!("stats command failed: {err}");
    }
}
