use crate::app::AppState;
use crate::handlers::common::is_allowed;
use crate::navigation::encode_nav;
use crate::services::i18n::SUPPORTED_LANGUAGES;
use crate::telegram::{CallbackQuery, InlineKeyboardButton, InlineKeyboardMarkup, Message, Update};
use std::sync::Arc;

pub async fn language_cmd(state: &Arc<AppState>, update: &Update, msg: &Message, args: &[String]) {
    let Some(user) = update.effective_user() else {
        return;
    };
    if args.is_empty() {
        let current_lang = state.favorites.get_user_language(user.id).await;
        let supported = state.service.i18n.supported_languages();
        let lang_name = supported
            .get(&current_lang)
            .cloned()
            .unwrap_or_else(|| current_lang.clone());
        let usage = state.service.i18n.t("lang_usage", &current_lang);
        let keyboard = InlineKeyboardMarkup::new(vec![
            vec![InlineKeyboardButton::callback("中文", "lang:zh_CN")],
            vec![InlineKeyboardButton::callback("English", "lang:en_US")],
            vec![InlineKeyboardButton::callback("日本語", "lang:ja_JP")],
            vec![InlineKeyboardButton::callback(
                state.service.i18n.t("nav_menu", &current_lang),
                encode_nav("menu", &[]),
            )],
        ]);
        let current_text = state
            .service
            .i18n
            .tf("lang_current", &current_lang, &[&lang_name]);
        let text = format!("🌐 {current_text}\n\n{usage}");
        if let Err(err) = state
            .telegram
            .send_message(msg.chat.id, &text, Some("HTML"), Some(&keyboard), true)
            .await
        {
            tracing::error!("language prompt failed: {err}");
        }
        return;
    }

    let lang = args[0].trim().to_string();
    if !state.service.i18n.is_supported(&lang) {
        let supported = SUPPORTED_LANGUAGES.join(", ");
        let text = state
            .service
            .i18n
            .tf("lang_invalid", "zh_CN", &[&supported]);
        let _ = state
            .telegram
            .send_message(msg.chat.id, &text, None, None, true)
            .await;
        return;
    }

    state.favorites.set_user_language(user.id, &lang).await;
    let lang_name = state
        .service
        .i18n
        .supported_languages()
        .get(&lang)
        .cloned()
        .unwrap_or_else(|| lang.clone());
    let text = state.service.i18n.tf("lang_set", &lang, &[&lang_name]);
    let _ = state
        .telegram
        .send_message(msg.chat.id, &text, None, None, true)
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
    if !data.starts_with("lang:") {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    }
    let lang = &data[5..];
    if !state.service.i18n.is_supported(lang) {
        let _ = state
            .telegram
            .answer_callback_query(&q.id, None, false)
            .await;
        return;
    }
    let _ = state
        .telegram
        .answer_callback_query(&q.id, None, false)
        .await;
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
    let text = state.service.i18n.tf("lang_set", lang, &[&lang_name]);
    if let Err(err) = state
        .telegram
        .edit_message_text(msg.chat.id, msg.message_id, &text, None, None, true)
        .await
    {
        tracing::debug!("language callback edit failed: {err}");
    }
}
