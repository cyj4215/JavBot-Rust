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

fn retry_delay(err: &TelegramError, attempt: u32) -> Option<Duration> {
    if err.is_bad_request() || attempt >= 2 {
        return None;
    }
    let wait = if let Some(retry) = err.retry_after() {
        retry.min(30.0)
    } else {
        match err {
            TelegramError::Network(_) | TelegramError::Api { .. } => 2f64.powi(attempt as i32),
            TelegramError::BadRequest(_) => return None,
        }
    };
    Some(Duration::from_secs_f64(wait.max(0.1)))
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
                    let Some(delay) = retry_delay(&err, attempt) else {
                        return Err(err);
                    };
                    tracing::warn!(
                        "Telegram {method} 失败，{:.1}s 后重试: {err}",
                        delay.as_secs_f64()
                    );
                    tokio::time::sleep(delay).await;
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
                self.send_multipart(
                    "sendPhoto",
                    move || -> Result<reqwest::multipart::Form, TelegramError> {
                        let mut form = reqwest::multipart::Form::new()
                            .text("chat_id", chat_id.to_string())
                            .text("caption", caption.to_string())
                            .part(
                                "photo",
                                reqwest::multipart::Part::bytes(bytes.clone())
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
                        Ok(form)
                    },
                )
                .await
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
        let mut photo_parts: Vec<(String, String, Vec<u8>)> = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let mut obj = json!({"type": "photo"});
            match &item.photo {
                PhotoInput::Url(url) => obj["media"] = json!(url),
                PhotoInput::Bytes(bytes) => {
                    let field = format!("photo{index}");
                    obj["media"] = json!(format!("attach://{field}"));
                    photo_parts.push((field, format!("cover{index}.jpg"), bytes.clone()));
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
        let media_json = serde_json::to_string(&media).unwrap_or_else(|_| "[]".to_string());
        self.send_multipart(
            "sendMediaGroup",
            move || -> Result<reqwest::multipart::Form, TelegramError> {
                let mut form = reqwest::multipart::Form::new().text("chat_id", chat_id.to_string());
                for (field, filename, bytes) in &photo_parts {
                    form = form.part(
                        field.clone(),
                        reqwest::multipart::Part::bytes(bytes.clone())
                            .file_name(filename.clone())
                            .mime_str("image/jpeg")
                            .map_err(|e| TelegramError::Network(e.to_string()))?,
                    );
                }
                Ok(form.text("media", media_json.clone()))
            },
        )
        .await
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
                let media_json = serde_json::to_string(&media).unwrap_or_else(|_| "{}".to_string());
                self.send_multipart(
                    "editMessageMedia",
                    move || -> Result<reqwest::multipart::Form, TelegramError> {
                        let mut form = reqwest::multipart::Form::new()
                            .text("chat_id", chat_id.to_string())
                            .text("message_id", message_id.to_string())
                            .text("media", media_json.clone())
                            .part(
                                "photo",
                                reqwest::multipart::Part::bytes(bytes.clone())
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
                        Ok(form)
                    },
                )
                .await
            }
        }
    }

    async fn send_multipart<T, F>(&self, method: &str, mut make_form: F) -> Result<T, TelegramError>
    where
        T: DeserializeOwned,
        F: FnMut() -> Result<reqwest::multipart::Form, TelegramError>,
    {
        let url = self.url(method);
        let mut attempt = 0u32;
        loop {
            let form = make_form()?;
            let outcome: Result<T, TelegramError> = async {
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
            .await;
            match outcome {
                Ok(value) => return Ok(value),
                Err(err) => {
                    let Some(delay) = retry_delay(&err, attempt) else {
                        return Err(err);
                    };
                    tracing::warn!(
                        "Telegram {method} 失败，{:.1}s 后重试: {err}",
                        delay.as_secs_f64()
                    );
                    tokio::time::sleep(delay).await;
                    attempt += 1;
                }
            }
        }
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
        let filename = filename.to_string();
        self.send_multipart(
            "sendDocument",
            move || -> Result<reqwest::multipart::Form, TelegramError> {
                let mut form = reqwest::multipart::Form::new()
                    .text("chat_id", chat_id.to_string())
                    .part(
                        "document",
                        reqwest::multipart::Part::bytes(bytes.clone())
                            .file_name(filename.clone())
                            .mime_str("application/json")
                            .map_err(|e| TelegramError::Network(e.to_string()))?,
                    );
                if let Some(caption) = caption {
                    form = form.text("caption", caption.to_string());
                }
                Ok(form)
            },
        )
        .await
    }

    pub async fn send_message_text(
        &self,
        chat_id: i64,
        text: &str,
    ) -> Result<Message, TelegramError> {
        self.send_message(chat_id, text, None, None, true).await
    }

    /// Bot API 10.1 `sendRichMessage` with an HTML rich message body.
    pub async fn send_rich_message(
        &self,
        chat_id: i64,
        html: &str,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TelegramError> {
        let mut body = json!({
            "chat_id": chat_id,
            "rich_message": {"html": html, "skip_entity_detection": true},
        });
        if let Some(markup) = reply_markup {
            body["reply_markup"] = serde_json::to_value(markup).unwrap_or(Value::Null);
        }
        self.call_json("sendRichMessage", &body).await
    }

    /// `editMessageText` carrying `rich_message` (Bot API 10.1).
    pub async fn edit_message_rich_text(
        &self,
        chat_id: i64,
        message_id: i64,
        html: &str,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TelegramError> {
        let mut body = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "rich_message": {"html": html, "skip_entity_detection": true},
        });
        if let Some(markup) = reply_markup {
            body["reply_markup"] = serde_json::to_value(markup).unwrap_or(Value::Null);
        }
        self.call_json("editMessageText", &body).await
    }

    pub async fn send_chat_action(
        &self,
        chat_id: i64,
        action: &str,
    ) -> Result<bool, TelegramError> {
        self.call_json(
            "sendChatAction",
            &json!({"chat_id": chat_id, "action": action}),
        )
        .await
    }

    pub async fn set_my_description(
        &self,
        description: &str,
        language_code: Option<&str>,
    ) -> Result<bool, TelegramError> {
        let mut body = json!({"description": description});
        if let Some(code) = language_code {
            body["language_code"] = json!(code);
        }
        self.call_json("setMyDescription", &body).await
    }

    pub async fn set_my_short_description(
        &self,
        description: &str,
        language_code: Option<&str>,
    ) -> Result<bool, TelegramError> {
        let mut body = json!({"short_description": description});
        if let Some(code) = language_code {
            body["language_code"] = json!(code);
        }
        self.call_json("setMyShortDescription", &body).await
    }

    /// Send a rich HTML card via `sendRichMessage`; on failure degrade to a
    /// plain HTML `sendMessage` built with `rich_to_basic_html`.
    pub async fn send_card(
        &self,
        chat_id: i64,
        html: &str,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TelegramError> {
        match self.send_rich_message(chat_id, html, reply_markup).await {
            Ok(message) => Ok(message),
            Err(rich_err) => {
                tracing::debug!("sendRichMessage 失败，降级为普通 HTML 消息: {rich_err}");
                let basic = crate::formatters::ui::rich_to_basic_html(html);
                self.send_message(chat_id, &basic, Some("HTML"), reply_markup, true)
                    .await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[derive(Clone, Debug)]
    struct RecordedCall {
        path: String,
        body: Value,
    }

    struct MockApi {
        base_url: String,
        calls: Arc<Mutex<Vec<RecordedCall>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for MockApi {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    impl MockApi {
        async fn start<F>(respond: F) -> Self
        where
            F: Fn(&str, &Value) -> Value + Send + Sync + 'static,
        {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let calls = Arc::new(Mutex::new(Vec::new()));
            let calls_bg = calls.clone();
            let respond = Arc::new(respond);
            let task = tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = listener.accept().await else {
                        break;
                    };
                    let calls = calls_bg.clone();
                    let respond = respond.clone();
                    tokio::spawn(async move {
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 4096];
                        let header_end;
                        loop {
                            let Ok(n) = stream.read(&mut chunk).await else {
                                return;
                            };
                            if n == 0 {
                                return;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                header_end = pos + 4;
                                break;
                            }
                        }
                        let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
                        let content_length = headers
                            .lines()
                            .find_map(|line| {
                                let (k, v) = line.split_once(':')?;
                                if k.eq_ignore_ascii_case("content-length") {
                                    v.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        while buf.len() < header_end + content_length {
                            let Ok(n) = stream.read(&mut chunk).await else {
                                return;
                            };
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                        }
                        let raw =
                            String::from_utf8_lossy(&buf[header_end..header_end + content_length])
                                .to_string();
                        let body = serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null);
                        let first_line = headers.lines().next().unwrap_or("");
                        let path = first_line
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("")
                            .to_string();
                        let method = path.rsplit('/').next().unwrap_or("").to_string();
                        calls.lock().unwrap().push(RecordedCall {
                            path: path.clone(),
                            body: body.clone(),
                        });
                        let value = respond(&method, &body);
                        let response = value.to_string();
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            response.len(),
                            response
                        );
                        let _ = stream.write_all(reply.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    });
                }
            });
            Self {
                base_url: format!("http://{addr}"),
                calls,
                task,
            }
        }

        fn client(&self) -> TelegramClient {
            TelegramClient::new("test-token", "")
                .unwrap()
                .with_base_url(self.base_url.clone())
        }

        fn take(&self) -> Vec<RecordedCall> {
            std::mem::take(&mut *self.calls.lock().unwrap())
        }
    }

    fn ok_message(body: &Value) -> Value {
        let id = body.get("message_id").and_then(Value::as_i64).unwrap_or(11);
        json!({
            "ok": true,
            "result": {
                "message_id": id,
                "chat": {"id": body.get("chat_id").and_then(Value::as_i64).unwrap_or(0), "type": "private"}
            }
        })
    }

    fn ok_true() -> Value {
        json!({"ok": true, "result": true})
    }

    #[test]
    fn retry_delay_matches_python_policy() {
        assert!(retry_delay(&TelegramError::BadRequest("bad".into()), 0).is_none());
        assert!(retry_delay(&TelegramError::Network("net".into()), 2).is_none());
        let first = retry_delay(&TelegramError::Network("net".into()), 0).unwrap();
        assert!((first.as_secs_f64() - 1.0).abs() < 1e-9);
        let second = retry_delay(&TelegramError::Network("net".into()), 1).unwrap();
        assert!((second.as_secs_f64() - 2.0).abs() < 1e-9);
        let capped = retry_delay(
            &TelegramError::Api {
                code: Some(429),
                description: "rate".into(),
                retry_after: Some(60.0),
            },
            0,
        )
        .unwrap();
        assert!((capped.as_secs_f64() - 30.0).abs() < 1e-9);
        let api = retry_delay(
            &TelegramError::Api {
                code: Some(500),
                description: "server".into(),
                retry_after: None,
            },
            1,
        )
        .unwrap();
        assert!((api.as_secs_f64() - 2.0).abs() < 1e-9);
    }

    #[tokio::test]
    async fn multipart_send_retries_after_telegram_429() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_bg = attempts.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let attempts = attempts_bg.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 2048];
                    let header_end;
                    loop {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let content_length = headers
                        .lines()
                        .find_map(|line| {
                            let (key, value) = line.split_once(':')?;
                            if key.eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    while buf.len() < header_end + content_length {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let count = attempts.fetch_add(1, Ordering::SeqCst);
                    let body = if count == 0 {
                        r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":0}}"#
                    } else {
                        r#"{"ok":true,"result":{"message_id":7,"chat":{"id":42,"type":"private"}}}"#
                    };
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(reply.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        let client = TelegramClient::new("test-token", "")
            .unwrap()
            .with_base_url(format!("http://{addr}"));
        let message = client
            .send_document(42, "fav.json", b"{}".to_vec(), None)
            .await
            .unwrap();
        assert_eq!(message.message_id, 7);
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        server.abort();
    }

    #[tokio::test]
    async fn send_rich_message_posts_rich_body_only() {
        let mock = MockApi::start(|method, body| {
            if method == "sendRichMessage" {
                ok_message(body)
            } else {
                json!({"ok": false, "error_code": 500, "description": "unexpected"})
            }
        })
        .await;
        let kb = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback("go", "a")]]);
        let message = mock
            .client()
            .send_rich_message(42, "<h3>T</h3>", Some(&kb))
            .await
            .unwrap();
        assert_eq!(message.message_id, 11);
        let calls = mock.take();
        assert_eq!(calls.len(), 1);
        assert!(
            calls[0].path.ends_with("/botest-token/sendRichMessage")
                || calls[0].path.ends_with("/bottest-token/sendRichMessage")
        );
        let body = &calls[0].body;
        assert_eq!(body["chat_id"], 42);
        assert_eq!(
            body["rich_message"],
            json!({"html": "<h3>T</h3>", "skip_entity_detection": true})
        );
        assert_eq!(body["reply_markup"]["inline_keyboard"][0][0]["text"], "go");
        for forbidden in ["text", "parse_mode", "link_preview_options"] {
            assert!(
                body.get(forbidden).is_none(),
                "unexpected {forbidden}: {body}"
            );
        }
    }

    #[tokio::test]
    async fn edit_message_rich_text_posts_rich_message_with_id() {
        let mock = MockApi::start(|method, body| {
            if method == "editMessageText" {
                ok_message(body)
            } else {
                json!({"ok": false, "error_code": 500, "description": "unexpected"})
            }
        })
        .await;
        let message = mock
            .client()
            .edit_message_rich_text(42, 77, "<p>hi</p>", None)
            .await
            .unwrap();
        assert_eq!(message.message_id, 77);
        let calls = mock.take();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].path.ends_with("/editMessageText"));
        let body = &calls[0].body;
        assert_eq!(body["chat_id"], 42);
        assert_eq!(body["message_id"], 77);
        assert_eq!(
            body["rich_message"],
            json!({"html": "<p>hi</p>", "skip_entity_detection": true})
        );
        assert!(body.get("reply_markup").is_none());
        assert!(body.get("text").is_none());
        assert!(body.get("parse_mode").is_none());
    }

    #[tokio::test]
    async fn send_chat_action_and_bot_descriptions_post_expected_bodies() {
        let mock = MockApi::start(|_method, _body| ok_true()).await;
        let client = mock.client();
        assert!(client.send_chat_action(42, "typing").await.unwrap());
        assert!(client.set_my_description("desc", Some("en")).await.unwrap());
        assert!(
            client
                .set_my_short_description("short", Some("ja"))
                .await
                .unwrap()
        );
        assert!(client.set_my_description("desc2", None).await.unwrap());
        assert!(
            client
                .set_my_short_description("short2", None)
                .await
                .unwrap()
        );
        let calls = mock.take();
        assert_eq!(calls.len(), 5);
        assert!(calls[0].path.ends_with("/sendChatAction"));
        assert_eq!(calls[0].body, json!({"chat_id": 42, "action": "typing"}));
        assert!(calls[1].path.ends_with("/setMyDescription"));
        assert_eq!(
            calls[1].body,
            json!({"description": "desc", "language_code": "en"})
        );
        assert!(calls[2].path.ends_with("/setMyShortDescription"));
        assert_eq!(
            calls[2].body,
            json!({"short_description": "short", "language_code": "ja"})
        );
        assert_eq!(calls[3].body, json!({"description": "desc2"}));
        assert_eq!(calls[4].body, json!({"short_description": "short2"}));
    }

    #[tokio::test]
    async fn send_card_uses_rich_message_when_supported() {
        let mock = MockApi::start(|method, body| {
            if method == "sendRichMessage" {
                ok_message(body)
            } else {
                json!({"ok": false, "error_code": 500, "description": "unexpected"})
            }
        })
        .await;
        let message = mock
            .client()
            .send_card(42, "<h3>T</h3><footer>x</footer>", None)
            .await
            .unwrap();
        assert_eq!(message.message_id, 11);
        let calls = mock.take();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].path.ends_with("/sendRichMessage"));
        assert_eq!(
            calls[0].body["rich_message"],
            json!({"html": "<h3>T</h3><footer>x</footer>", "skip_entity_detection": true})
        );
    }

    #[tokio::test]
    async fn send_card_degrades_to_send_message_html_when_rich_returns_400() {
        let mock = MockApi::start(|method, body| match method {
            "sendRichMessage" => json!({
                "ok": false,
                "error_code": 400,
                "description": "Rich messages unavailable"
            }),
            "sendMessage" => ok_message(body),
            _ => json!({"ok": false, "error_code": 500, "description": "unexpected"}),
        })
        .await;
        let kb = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback("go", "a")]]);
        let html = "<h3>Title</h3><p>Body <b>bold</b></p><footer>foot</footer>";
        let message = mock.client().send_card(42, html, Some(&kb)).await.unwrap();
        assert_eq!(message.message_id, 11);
        let calls = mock.take();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert!(calls[0].path.ends_with("/sendRichMessage"));
        assert!(calls[1].path.ends_with("/sendMessage"));
        let body = &calls[1].body;
        assert_eq!(body["chat_id"], 42);
        let text = body["text"].as_str().unwrap();
        assert!(text.contains("<b>Title</b>"), "{text}");
        assert!(text.contains("<b>bold</b>"), "{text}");
        assert!(text.contains("<i>foot</i>"), "{text}");
        assert!(!text.contains("<h3"), "{text}");
        assert!(!text.contains("<p>"), "{text}");
        assert!(!text.contains("<footer>"), "{text}");
        assert_eq!(body["parse_mode"], "HTML");
        assert_eq!(body["reply_markup"]["inline_keyboard"][0][0]["text"], "go");
    }

    #[tokio::test]
    async fn send_card_returns_second_error_when_fallback_also_fails() {
        let mock = MockApi::start(
            |_method, _body| json!({"ok": false, "error_code": 400, "description": "still broken"}),
        )
        .await;
        let err = mock
            .client()
            .send_card(42, "<h3>T</h3>", None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("still broken"), "{err}");
        let calls = mock.take();
        assert_eq!(calls.len(), 2);
        assert!(calls[0].path.ends_with("/sendRichMessage"));
        assert!(calls[1].path.ends_with("/sendMessage"));
    }
}
