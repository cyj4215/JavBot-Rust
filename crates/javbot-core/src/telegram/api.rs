use super::types::*;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum TelegramError {
    Api {
        code: Option<i64>,
        description: String,
        retry_after: Option<f64>,
    },
    BadRequest(String),
    Network(String),
}

impl std::fmt::Display for TelegramError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TelegramError::Api {
                code,
                description,
                retry_after,
            } => {
                write!(
                    f,
                    "Telegram API error {:?}: {} retry_after={:?}",
                    code, description, retry_after
                )
            }
            TelegramError::BadRequest(msg) => write!(f, "BadRequest: {msg}"),
            TelegramError::Network(msg) => write!(f, "Network: {msg}"),
        }
    }
}

impl std::error::Error for TelegramError {}

impl TelegramError {
    pub fn is_bad_request(&self) -> bool {
        match self {
            TelegramError::BadRequest(_) => true,
            TelegramError::Api {
                code, description, ..
            } => {
                *code == Some(400)
                    || description
                        .to_lowercase()
                        .contains("message is not modified")
            }
            _ => false,
        }
    }
    pub fn is_not_modified(&self) -> bool {
        match self {
            TelegramError::Api { description, .. } | TelegramError::BadRequest(description) => {
                description
                    .to_lowercase()
                    .contains("message is not modified")
            }
            _ => false,
        }
    }
    pub fn retry_after(&self) -> Option<f64> {
        match self {
            TelegramError::Api { retry_after, .. } => *retry_after,
            _ => None,
        }
    }
}

#[derive(Clone)]
pub enum PhotoInput {
    Url(String),
    Bytes(Vec<u8>),
}

#[derive(Clone)]
pub struct MediaGroupItem {
    pub photo: PhotoInput,
    pub caption: Option<String>,
    pub parse_mode: Option<String>,
}

#[derive(Clone)]
pub struct TelegramClient {
    http: reqwest::Client,
    token: String,
    api_base: String,
}

impl TelegramClient {
    pub fn new(token: &str, proxy_addr: &str) -> Result<Self, String> {
        let mut builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(90));
        if !proxy_addr.trim().is_empty() {
            let proxy = reqwest::Proxy::all(proxy_addr)
                .map_err(|e| format!("invalid proxy {proxy_addr}: {e}"))?;
            builder = builder.proxy(proxy);
        }
        let http = builder
            .build()
            .map_err(|e| format!("failed to build http client: {e}"))?;
        Ok(Self {
            http,
            token: token.to_string(),
            api_base: "https://api.telegram.org".to_string(),
        })
    }

    pub fn with_base_url(mut self, base: impl Into<String>) -> Self {
        self.api_base = base.into();
        self
    }

    fn url(&self, method: &str) -> String {
        format!("{}/bot{}/{}", self.api_base, self.token, method)
    }

    fn parse_envelope<T: DeserializeOwned>(&self, value: Value) -> Result<T, TelegramError> {
        let ok = value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        if ok {
            let result = value
                .get("result")
                .cloned()
                .ok_or_else(|| TelegramError::Network("missing result".to_string()))?;
            return serde_json::from_value(result)
                .map_err(|e| TelegramError::Network(format!("invalid telegram result: {e}")));
        }
        let description = value
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown error")
            .to_string();
        let code = value.get("error_code").and_then(|v| v.as_i64());
        let retry_after = value
            .get("parameters")
            .and_then(|p| p.get("retry_after"))
            .and_then(|v| v.as_f64());
        if code == Some(400) {
            Err(TelegramError::BadRequest(description))
        } else {
            Err(TelegramError::Api {
                code,
                description,
                retry_after,
            })
        }
    }

    async fn send_json<T: DeserializeOwned>(
        &self,
        method: &str,
        body: &Value,
    ) -> Result<T, TelegramError> {
        let url = self.url(method);
        let resp = self
            .http
            .post(&url)
            .json(body)
            .send()
            .await
            .map_err(|e| TelegramError::Network(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TelegramError::Network(e.to_string()))?;
        let value: Value = serde_json::from_str(&text).map_err(|e| {
            TelegramError::Network(format!("http {status}, invalid json: {e}: {text}"))
        })?;
        self.parse_envelope(value)
    }

    pub async fn call_json<T: DeserializeOwned>(
        &self,
        method: &str,
        body: &Value,
    ) -> Result<T, TelegramError> {
        let mut attempt = 0u32;
        loop {
            match self.send_json::<T>(method, body).await {
                Ok(v) => return Ok(v),
                Err(err) => {
                    if err.is_bad_request() {
                        return Err(err);
                    }
                    if attempt >= 2 {
                        return Err(err);
                    }
                    let wait = if let Some(retry) = err.retry_after() {
                        retry.min(30.0)
                    } else {
                        match err {
                            TelegramError::Network(_) | TelegramError::Api { .. } => {
                                2f64.powi(attempt as i32)
                            }
                            TelegramError::BadRequest(_) => return Err(err),
                        }
                    };
                    tracing::warn!("Telegram {method} 失败，{:.1}s 后重试: {err}", wait);
                    tokio::time::sleep(Duration::from_secs_f64(wait.max(0.1))).await;
                    attempt += 1;
                }
            }
        }
    }

    pub async fn get_updates(
        &self,
        offset: Option<i64>,
        timeout: i64,
    ) -> Result<Vec<Update>, TelegramError> {
        let mut body = json!({
            "timeout": timeout,
            "allowed_updates": ["message", "callback_query"],
        });
        if let Some(offset) = offset {
            body["offset"] = json!(offset);
        }
        let url = self.url("getUpdates");
        let resp = self
            .http
            .post(&url)
            .json(&body)
            .timeout(Duration::from_secs((timeout + 20).max(30) as u64))
            .send()
            .await
            .map_err(|e| TelegramError::Network(e.to_string()))?;
        let text = resp
            .text()
            .await
            .map_err(|e| TelegramError::Network(e.to_string()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| TelegramError::Network(format!("invalid getUpdates response: {e}")))?;
        let parsed: Vec<Update> = self.parse_envelope(value)?;
        Ok(parsed)
    }

    pub async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        parse_mode: Option<&str>,
        reply_markup: Option<&InlineKeyboardMarkup>,
        disable_web_page_preview: bool,
    ) -> Result<Message, TelegramError> {
        let mut body = json!({
            "chat_id": chat_id,
            "text": text,
            "disable_web_page_preview": disable_web_page_preview,
            "link_preview_options": {"is_disabled": disable_web_page_preview},
        });
        if let Some(mode) = parse_mode {
            body["parse_mode"] = json!(mode);
        }
        if let Some(markup) = reply_markup {
            body["reply_markup"] = serde_json::to_value(markup).unwrap_or(Value::Null);
        }
        self.call_json("sendMessage", &body).await
    }

    pub async fn edit_message_text(
        &self,
        chat_id: i64,
        message_id: i64,
        text: &str,
        parse_mode: Option<&str>,
        reply_markup: Option<&InlineKeyboardMarkup>,
        disable_web_page_preview: bool,
    ) -> Result<Message, TelegramError> {
        let mut body = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "text": text,
            "disable_web_page_preview": disable_web_page_preview,
            "link_preview_options": {"is_disabled": disable_web_page_preview},
        });
        if let Some(mode) = parse_mode {
            body["parse_mode"] = json!(mode);
        }
        if let Some(markup) = reply_markup {
            body["reply_markup"] = serde_json::to_value(markup).unwrap_or(Value::Null);
        }
        self.call_json("editMessageText", &body).await
    }

    pub async fn edit_message_reply_markup(
        &self,
        chat_id: i64,
        message_id: i64,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TelegramError> {
        let mut body = json!({"chat_id": chat_id, "message_id": message_id});
        if let Some(markup) = reply_markup {
            body["reply_markup"] = serde_json::to_value(markup).unwrap_or(Value::Null);
        }
        self.call_json("editMessageReplyMarkup", &body).await
    }

    pub async fn edit_message_caption(
        &self,
        chat_id: i64,
        message_id: i64,
        caption: &str,
        parse_mode: Option<&str>,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TelegramError> {
        let mut body = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "caption": caption,
        });
        if let Some(mode) = parse_mode {
            body["parse_mode"] = json!(mode);
        }
        if let Some(markup) = reply_markup {
            body["reply_markup"] = serde_json::to_value(markup).unwrap_or(Value::Null);
        }
        self.call_json("editMessageCaption", &body).await
    }

    pub async fn send_photo(
        &self,
        chat_id: i64,
        photo: PhotoInput,
        caption: &str,
        parse_mode: Option<&str>,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TelegramError> {
        match photo {
            PhotoInput::Url(url) => {
                let mut body = json!({"chat_id": chat_id, "photo": url, "caption": caption});
                if let Some(mode) = parse_mode {
                    body["parse_mode"] = json!(mode);
                }
                if let Some(markup) = reply_markup {
                    body["reply_markup"] = serde_json::to_value(markup).unwrap_or(Value::Null);
                }
                self.call_json("sendPhoto", &body).await
            }
            PhotoInput::Bytes(bytes) => {
                let mut form = reqwest::multipart::Form::new()
                    .text("chat_id", chat_id.to_string())
                    .text("caption", caption.to_string())
                    .part(
                        "photo",
                        reqwest::multipart::Part::bytes(bytes)
                            .file_name("cover.jpg")
                            .mime_str("image/jpeg")
                            .map_err(|e| TelegramError::Network(e.to_string()))?,
                    );
                if let Some(mode) = parse_mode {
                    form = form.text("parse_mode", mode.to_string());
                }
                if let Some(markup) = reply_markup {
                    form = form.text(
                        "reply_markup",
                        serde_json::to_string(markup).unwrap_or_else(|_| "{}".to_string()),
                    );
                }
                self.send_multipart("sendPhoto", form).await
            }
        }
    }

    pub async fn send_media_group(
        &self,
        chat_id: i64,
        items: &[MediaGroupItem],
    ) -> Result<Vec<Message>, TelegramError> {
        let use_multipart = items
            .iter()
            .any(|item| matches!(item.photo, PhotoInput::Bytes(_)));
        if !use_multipart {
            let media: Vec<Value> = items
                .iter()
                .map(|item| {
                    let mut obj = json!({
                        "type": "photo",
                        "media": match &item.photo {
                            PhotoInput::Url(url) => url.clone(),
                            PhotoInput::Bytes(_) => String::new(),
                        }
                    });
                    if let Some(caption) = &item.caption {
                        obj["caption"] = json!(caption);
                    }
                    if let Some(mode) = &item.parse_mode {
                        obj["parse_mode"] = json!(mode);
                    }
                    obj
                })
                .collect();
            let body = json!({"chat_id": chat_id, "media": media});
            return self.call_json("sendMediaGroup", &body).await;
        }
        let mut media: Vec<Value> = Vec::with_capacity(items.len());
        let mut form = reqwest::multipart::Form::new().text("chat_id", chat_id.to_string());
        for (index, item) in items.iter().enumerate() {
            let mut obj = json!({"type": "photo"});
            match &item.photo {
                PhotoInput::Url(url) => obj["media"] = json!(url),
                PhotoInput::Bytes(bytes) => {
                    let field = format!("photo{index}");
                    obj["media"] = json!(format!("attach://{field}"));
                    form = form.part(
                        field,
                        reqwest::multipart::Part::bytes(bytes.clone())
                            .file_name(format!("cover{index}.jpg"))
                            .mime_str("image/jpeg")
                            .map_err(|e| TelegramError::Network(e.to_string()))?,
                    );
                }
            }
            if let Some(caption) = &item.caption {
                obj["caption"] = json!(caption);
            }
            if let Some(mode) = &item.parse_mode {
                obj["parse_mode"] = json!(mode);
            }
            media.push(obj);
        }
        form = form.text(
            "media",
            serde_json::to_string(&media).unwrap_or_else(|_| "[]".to_string()),
        );
        self.send_multipart("sendMediaGroup", form).await
    }

    pub async fn edit_message_media_photo(
        &self,
        chat_id: i64,
        message_id: i64,
        photo: PhotoInput,
        caption: &str,
        parse_mode: Option<&str>,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TelegramError> {
        match photo {
            PhotoInput::Url(url) => {
                let media = json!({"type": "photo", "media": url, "caption": caption, "parse_mode": parse_mode.unwrap_or("HTML")});
                let mut body =
                    json!({"chat_id": chat_id, "message_id": message_id, "media": media});
                if let Some(markup) = reply_markup {
                    body["reply_markup"] = serde_json::to_value(markup).unwrap_or(Value::Null);
                }
                self.call_json("editMessageMedia", &body).await
            }
            PhotoInput::Bytes(bytes) => {
                let media = json!({"type": "photo", "media": "attach://photo", "caption": caption, "parse_mode": parse_mode.unwrap_or("HTML")});
                let mut form = reqwest::multipart::Form::new()
                    .text("chat_id", chat_id.to_string())
                    .text("message_id", message_id.to_string())
                    .text(
                        "media",
                        serde_json::to_string(&media).unwrap_or_else(|_| "{}".to_string()),
                    )
                    .part(
                        "photo",
                        reqwest::multipart::Part::bytes(bytes)
                            .file_name("cover.jpg")
                            .mime_str("image/jpeg")
                            .map_err(|e| TelegramError::Network(e.to_string()))?,
                    );
                if let Some(markup) = reply_markup {
                    form = form.text(
                        "reply_markup",
                        serde_json::to_string(markup).unwrap_or_else(|_| "{}".to_string()),
                    );
                }
                self.send_multipart("editMessageMedia", form).await
            }
        }
    }

    async fn send_multipart<T: DeserializeOwned>(
        &self,
        method: &str,
        form: reqwest::multipart::Form,
    ) -> Result<T, TelegramError> {
        let url = self.url(method);
        let resp = self
            .http
            .post(&url)
            .multipart(form)
            .send()
            .await
            .map_err(|e| TelegramError::Network(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TelegramError::Network(e.to_string()))?;
        let value: Value = serde_json::from_str(&text).map_err(|e| {
            TelegramError::Network(format!("http {status}, invalid json: {e}: {text}"))
        })?;
        self.parse_envelope(value)
    }

    pub async fn answer_callback_query(
        &self,
        callback_query_id: &str,
        text: Option<&str>,
        show_alert: bool,
    ) -> Result<bool, TelegramError> {
        let mut body = json!({"callback_query_id": callback_query_id, "show_alert": show_alert});
        if let Some(text) = text {
            body["text"] = json!(text);
        }
        self.call_json("answerCallbackQuery", &body).await
    }

    pub async fn delete_message(
        &self,
        chat_id: i64,
        message_id: i64,
    ) -> Result<bool, TelegramError> {
        self.call_json(
            "deleteMessage",
            &json!({"chat_id": chat_id, "message_id": message_id}),
        )
        .await
    }

    pub async fn set_my_commands(
        &self,
        commands: &[BotCommand],
        language_code: Option<&str>,
    ) -> Result<bool, TelegramError> {
        let mut body = json!({"commands": commands});
        if let Some(code) = language_code {
            body["language_code"] = json!(code);
        }
        self.call_json("setMyCommands", &body).await
    }

    pub async fn set_chat_menu_button(&self) -> Result<bool, TelegramError> {
        self.call_json(
            "setChatMenuButton",
            &json!({"menu_button": {"type": "commands"}}),
        )
        .await
    }

    pub async fn send_document(
        &self,
        chat_id: i64,
        filename: &str,
        bytes: Vec<u8>,
        caption: Option<&str>,
    ) -> Result<Message, TelegramError> {
        let mut form = reqwest::multipart::Form::new()
            .text("chat_id", chat_id.to_string())
            .part(
                "document",
                reqwest::multipart::Part::bytes(bytes)
                    .file_name(filename.to_string())
                    .mime_str("application/json")
                    .map_err(|e| TelegramError::Network(e.to_string()))?,
            );
        if let Some(caption) = caption {
            form = form.text("caption", caption.to_string());
        }
        self.send_multipart("sendDocument", form).await
    }

    pub async fn send_message_text(
        &self,
        chat_id: i64,
        text: &str,
    ) -> Result<Message, TelegramError> {
        self.send_message(chat_id, text, None, None, true).await
    }
}
