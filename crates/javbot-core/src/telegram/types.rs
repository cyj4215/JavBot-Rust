use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct User {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub is_bot: bool,
    #[serde(default)]
    pub first_name: String,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub language_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Chat {
    #[serde(default)]
    pub id: i64,
    #[serde(rename = "type", default)]
    pub chat_type: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PhotoSize {
    #[serde(default)]
    pub file_id: String,
    #[serde(default)]
    pub width: i64,
    #[serde(default)]
    pub height: i64,
    #[serde(default)]
    pub file_size: Option<i64>,
}

/// Bot API 10.3 disabled-button marker (`{}`), makes a button non-clickable.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct DisabledButton {}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct InlineKeyboardButton {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callback_data: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Bot API 9.4 button style: `primary` / `success` / `danger`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Bot API 10.3 disabled marker (`DisabledButton {}`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<DisabledButton>,
}

impl InlineKeyboardButton {
    pub fn callback(text: impl Into<String>, callback_data: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            callback_data: Some(callback_data.into()),
            url: None,
            style: None,
            disabled: None,
        }
    }
    pub fn url(text: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            callback_data: None,
            url: Some(url.into()),
            style: None,
            disabled: None,
        }
    }
    /// Non-clickable button: only `text` and `disabled: {}`.
    pub fn disabled(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            callback_data: None,
            url: None,
            style: None,
            disabled: Some(DisabledButton {}),
        }
    }
    pub fn with_style(mut self, style: &str) -> Self {
        self.style = Some(style.to_string());
        self
    }
    /// Marks the button disabled and drops any `callback_data` / `url`.
    pub fn disable(mut self) -> Self {
        self.disabled = Some(DisabledButton {});
        self.callback_data = None;
        self.url = None;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct InlineKeyboardMarkup {
    pub inline_keyboard: Vec<Vec<InlineKeyboardButton>>,
}

impl InlineKeyboardMarkup {
    pub fn new(rows: Vec<Vec<InlineKeyboardButton>>) -> Self {
        Self {
            inline_keyboard: rows,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Message {
    #[serde(default)]
    pub message_id: i64,
    #[serde(default)]
    pub chat: Chat,
    #[serde(default)]
    pub from: Option<User>,
    #[serde(default)]
    pub date: i64,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub photo: Option<Vec<PhotoSize>>,
    #[serde(default)]
    pub reply_markup: Option<InlineKeyboardMarkup>,
    #[serde(default)]
    pub document: Option<Document>,
    #[serde(default)]
    pub reply_to_message: Option<Box<Message>>,
    #[serde(default)]
    pub rich_message: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Document {
    #[serde(default)]
    pub file_id: String,
    #[serde(default)]
    pub file_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CallbackQuery {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub from: User,
    #[serde(default)]
    pub message: Option<Message>,
    #[serde(default)]
    pub data: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Update {
    #[serde(default)]
    pub update_id: i64,
    #[serde(default)]
    pub message: Option<Message>,
    #[serde(default)]
    pub edited_message: Option<Message>,
    #[serde(default)]
    pub callback_query: Option<CallbackQuery>,
}

impl Update {
    pub fn effective_user(&self) -> Option<&User> {
        if let Some(q) = &self.callback_query {
            return Some(&q.from);
        }
        self.message
            .as_ref()
            .and_then(|m| m.from.as_ref())
            .or_else(|| self.edited_message.as_ref().and_then(|m| m.from.as_ref()))
    }

    pub fn effective_chat(&self) -> Option<&Chat> {
        if let Some(q) = &self.callback_query {
            return q.message.as_ref().map(|m| &m.chat);
        }
        self.message
            .as_ref()
            .map(|m| &m.chat)
            .or_else(|| self.edited_message.as_ref().map(|m| &m.chat))
    }

    pub fn effective_message(&self) -> Option<&Message> {
        if let Some(q) = &self.callback_query {
            return q.message.as_ref();
        }
        self.message.as_ref().or(self.edited_message.as_ref())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BotCommand {
    pub command: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ResponseParameters {
    #[serde(default)]
    pub migrate_to_chat_id: Option<i64>,
    #[serde(default)]
    pub retry_after: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiEnvelope<T> {
    pub ok: bool,
    #[serde(default)]
    pub result: Option<T>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub error_code: Option<i64>,
    #[serde(default)]
    pub parameters: Option<ResponseParameters>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn button_with_style_serializes_style_and_omits_none_fields() {
        let button = InlineKeyboardButton::callback("收藏", "act:1").with_style("success");
        let value = serde_json::to_value(&button).unwrap();
        assert_eq!(
            value,
            json!({"text": "收藏", "callback_data": "act:1", "style": "success"})
        );
        assert!(value.get("disabled").is_none());
    }

    #[test]
    fn plain_callback_and_url_buttons_omit_style_and_disabled() {
        for button in [
            InlineKeyboardButton::callback("go", "nav:page:1"),
            InlineKeyboardButton::url("site", "https://example.com"),
        ] {
            let value = serde_json::to_value(&button).unwrap();
            assert!(value.get("style").is_none(), "{value}");
            assert!(value.get("disabled").is_none(), "{value}");
            assert_eq!(button.style, None);
            assert_eq!(button.disabled, None);
        }
    }

    #[test]
    fn disabled_button_serializes_empty_object_without_action_fields() {
        let value = serde_json::to_value(InlineKeyboardButton::disabled("当前语言")).unwrap();
        assert_eq!(value, json!({"text": "当前语言", "disabled": {}}));
        assert!(value.get("callback_data").is_none());
        assert!(value.get("url").is_none());
        assert!(value.get("style").is_none());

        let chained = InlineKeyboardButton::callback("当前语言", "act:lang")
            .with_style("success")
            .disable();
        let value = serde_json::to_value(&chained).unwrap();
        assert_eq!(
            value,
            json!({"text": "当前语言", "style": "success", "disabled": {}})
        );
        assert!(value.get("callback_data").is_none());
        assert!(value.get("url").is_none());

        let from_url = InlineKeyboardButton::url("site", "https://example.com").disable();
        assert!(from_url.url.is_none());
        assert!(from_url.callback_data.is_none());
        assert_eq!(from_url.disabled, Some(DisabledButton {}));
    }

    #[test]
    fn disabled_button_marker_deserializes_and_equality_holds() {
        let parsed: DisabledButton = serde_json::from_value(json!({})).unwrap();
        assert_eq!(parsed, DisabledButton {});
        let button: InlineKeyboardButton =
            serde_json::from_value(json!({"text": "x", "disabled": {}})).unwrap();
        assert_eq!(button, InlineKeyboardButton::disabled("x"));
    }

    #[test]
    fn message_deserializes_rich_message_and_defaults_to_none() {
        let message: Message = serde_json::from_value(json!({
            "message_id": 5,
            "chat": {"id": 1, "type": "private"},
            "rich_message": {"html": "<h3>Title</h3>"}
        }))
        .unwrap();
        assert_eq!(
            message.rich_message,
            Some(json!({"html": "<h3>Title</h3>"}))
        );
        let plain: Message =
            serde_json::from_value(json!({"message_id": 6, "text": "hi"})).unwrap();
        assert!(plain.rich_message.is_none());
    }
}
