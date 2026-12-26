use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::ui::{join_blocks, rich_para, rich_table, rich_title};
use crate::handlers::common::{lang_for_update, make_translator};
use crate::navigation::encode_nav;
use crate::telegram::{InlineKeyboardButton, InlineKeyboardMarkup, Message, Update};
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
    let Some(user) = update.effective_user() else {
        return;
    };
    let stats = state.favorites.get_all_stats().await;
    let trans = make_translator(state, &lang);
    let t = &trans;
    let text = if stats.is_empty() {
        join_blocks(&[
            rich_title(&t("stats_title", &[])),
            rich_para(&t("stats_empty", &[])),
        ])
    } else {
        let rows: Vec<(String, String)> = STAT_KEYS
            .iter()
            .map(|(stat_key, label_key)| {
                let value = stats.get(*stat_key).copied().unwrap_or(0);
                // Rich messages do not support tap-to-copy on `<code>`;
                // render the plain value so no false affordance is shown.
                (t(label_key, &[]), value.to_string())
            })
            .collect();
        join_blocks(&[
            rich_title(&t("stats_title", &[])),
            rich_para(&format!("<i>{}</i>", t("stats_subtitle", &[]))),
            rich_table(&rows),
        ])
    };
    let keyboard = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        t("nav_menu", &[]),
        encode_nav("menu", &[]),
    )]]);
    if let Err(err) = state
        .activity
        .send_replace(
            &state.telegram,
            msg,
            user.id,
            SessionForm::Rich,
            &text,
            None,
            Some(&keyboard),
        )
        .await
    {
        tracing::error!("stats command failed: {err}");
    }
}
