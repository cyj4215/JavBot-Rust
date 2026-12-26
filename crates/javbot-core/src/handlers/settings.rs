use crate::activity::SessionForm;
use crate::app::AppState;
use crate::formatters::ui::{join_blocks, nl2br_paras, rich_para, rich_title};
use crate::handlers::common::{
    edit_html_or_send, is_allowed, lang_for_update, settings_view, t, tf,
};
use crate::navigation::encode_nav;
use crate::services::i18n::SUPPORTED_LANGUAGES;
use crate::telegram::{CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, Message, Update};
use std::sync::Arc;

fn after_action_keyboard(state: &Arc<AppState>, lang: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![vec![
        InlineKeyboardButton::callback(
            t(state, lang, "menu_settings"),
            encode_nav("settings", &[]),
        ),
        InlineKeyboardButton::callback(t(state, lang, "nav_menu"), encode_nav("menu", &[])),
    ]])
}

pub async fn language_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, args: &[String]) {
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang = lang_for_update(state, update).await;
    if args.is_empty() {
        let (text, keyboard) = settings_view(state, user.id, &lang).await;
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
            tracing::error!("language prompt failed: {err}");
        }
        return;
    }

    let requested = args[0].trim();
    if !state.service.i18n.is_supported(requested) {
        let supported = SUPPORTED_LANGUAGES.join(", ");
        let text = join_blocks(&[
            rich_title(&t(state, &lang, "settings_title")),
            rich_para(&tf(state, &lang, "lang_invalid", &[&supported])),
        ]);
        let keyboard = after_action_keyboard(state, &lang);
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
            tracing::error!("language error prompt failed: {err}");
        }
        return;
    }

    state.favorites.set_user_language(user.id, requested).await;
    let lang_name = state
        .service
        .i18n
        .supported_languages()
        .get(requested)
        .cloned()
        .unwrap_or_else(|| requested.to_string());
    let text = join_blocks(&[
        rich_title(&t(state, requested, "settings_title")),
        nl2br_paras(&tf(state, requested, "lang_set", &[&lang_name])),
    ]);
    let keyboard = after_action_keyboard(state, requested);
    let _ = state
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
        .await;
}

pub async fn language_callback(state: &Arc<AppState>, update: &Update, q: &CallbackQuery) {
    let Some(msg) = q.message.as_ref() else {
        return;
    };
    if !is_allowed(update, &state.config.allowed_user_ids) {
        let default = state.service.i18n.default_lang().to_string();
        let text = state.service.i18n.t("no_permission_alert", &default);
        let _ = state
            .telegram
            .answer_callback_query(&q.id, Some(&text), true)
            .await;
        return;
    }
    let data = q.data.as_deref().unwrap_or("");
    let Some(lang) = data.strip_prefix("lang:") else {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    };
    if !state.service.i18n.is_supported(lang) {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    }
    let Some(user) = update.effective_user() else {
        return;
    };
    let lang_name = state
        .service
        .i18n
        .supported_languages()
        .get(lang)
        .cloned()
        .unwrap_or_else(|| lang.to_string());
    state.favorites.set_user_language(user.id, lang).await;
    let toast = tf(state, lang, "lang_set", &[&lang_name]);
    let _ = state
        .telegram
        .answer_callback_query(&q.id, Some(&toast), false)
        .await;
    let (text, keyboard) = settings_view(state, user.id, lang).await;
    edit_html_or_send(state, msg.chat.id, msg.message_id, &text, Some(&keyboard)).await;
}
