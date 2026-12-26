use crate::telegram::{InlineKeyboardMarkup, Message, PhotoInput, TelegramClient, TelegramError};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex as AsyncMutex;

const MAX_USERS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionForm {
    Photo,
    Text,
    Rich,
}

#[derive(Debug, Clone)]
pub struct ActivitySession {
    pub user_id: i64,
    pub chat_id: i64,
    pub form: SessionForm,
    pub message_ids: Vec<i64>,
    pub rank_choices: HashMap<i64, String>,
    pub rank_back_nav: Option<String>,
}

#[derive(Default)]
struct Sessions {
    order: Vec<i64>,
    by_user: HashMap<i64, ActivitySession>,
}

pub struct ActivityManager {
    sessions: Mutex<Sessions>,
    locks: Mutex<HashMap<i64, Arc<AsyncMutex<()>>>>,
}

impl Default for ActivityManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityManager {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(Sessions::default()),
            locks: Mutex::new(HashMap::new()),
        }
    }

    fn user_lock(&self, user_id: i64) -> Arc<AsyncMutex<()>> {
        let mut locks = self.locks.lock();
        if !locks.contains_key(&user_id) {
            if locks.len() >= MAX_USERS
                && let Some(first) = locks.keys().next().copied()
            {
                locks.remove(&first);
            }
            locks.insert(user_id, Arc::new(AsyncMutex::new(())));
        }
        locks.get(&user_id).cloned().unwrap()
    }

    fn evict_if_needed(sessions: &mut Sessions) {
        if sessions.by_user.len() >= MAX_USERS && !sessions.order.is_empty() {
            let oldest = sessions.order.remove(0);
            sessions.by_user.remove(&oldest);
        }
    }

    pub fn register(&self, user_id: i64, chat_id: i64, message_id: i64, form: SessionForm) {
        let mut sessions = self.sessions.lock();
        Self::evict_if_needed(&mut sessions);
        sessions.order.retain(|id| *id != user_id);
        sessions.order.push(user_id);
        sessions.by_user.insert(
            user_id,
            ActivitySession {
                user_id,
                chat_id,
                form,
                message_ids: vec![message_id],
                rank_choices: HashMap::new(),
                rank_back_nav: None,
            },
        );
    }

    pub fn attach(&self, user_id: i64, message_id: i64) {
        let mut sessions = self.sessions.lock();
        if let Some(session) = sessions.by_user.get_mut(&user_id)
            && !session.message_ids.contains(&message_id)
        {
            session.message_ids.push(message_id);
        }
    }

    /// Drop attachment ids (for example the previous page's photo cards) from a
    /// session while always keeping its primary message first.
    pub fn detach(&self, user_id: i64, message_ids: &[i64]) {
        if message_ids.is_empty() {
            return;
        }
        let mut sessions = self.sessions.lock();
        if let Some(session) = sessions.by_user.get_mut(&user_id) {
            let primary = session.message_ids.first().copied();
            session
                .message_ids
                .retain(|id| Some(*id) == primary || !message_ids.contains(id));
        }
    }

    pub fn get(&self, user_id: i64) -> Option<ActivitySession> {
        self.sessions.lock().by_user.get(&user_id).cloned()
    }

    pub fn clear(&self, user_id: i64) {
        let mut sessions = self.sessions.lock();
        sessions.by_user.remove(&user_id);
        sessions.order.retain(|id| *id != user_id);
    }

    fn restore_callback_session(
        &self,
        q_data: &str,
        msg: &Message,
        user_id: i64,
    ) -> Option<ActivitySession> {
        let markup = msg.reply_markup.as_ref()?;
        let has_button = markup
            .inline_keyboard
            .iter()
            .flatten()
            .any(|b| b.callback_data.as_deref() == Some(q_data));
        if !has_button {
            return None;
        }
        let form = if msg.photo.as_ref().map(|p| !p.is_empty()).unwrap_or(false) {
            SessionForm::Photo
        } else if msg.rich_message.is_some() {
            SessionForm::Rich
        } else if msg.text.is_some() {
            SessionForm::Text
        } else {
            return None;
        };
        self.register(user_id, msg.chat.id, msg.message_id, form);
        self.get(user_id)
    }

    pub fn set_rank_state(
        &self,
        user_id: i64,
        choices: HashMap<i64, String>,
        back_nav: Option<String>,
    ) {
        let mut sessions = self.sessions.lock();
        if let Some(session) = sessions.by_user.get_mut(&user_id) {
            session.rank_choices = choices;
            session.rank_back_nav = back_nav;
        }
    }

    pub fn rank_state(&self, user_id: i64) -> Option<(HashMap<i64, String>, Option<String>)> {
        let sessions = self.sessions.lock();
        sessions
            .by_user
            .get(&user_id)
            .map(|s| (s.rank_choices.clone(), s.rank_back_nav.clone()))
    }

    pub fn clear_rank_state(&self, user_id: i64) {
        let mut sessions = self.sessions.lock();
        if let Some(session) = sessions.by_user.get_mut(&user_id) {
            session.rank_choices.clear();
            session.rank_back_nav = None;
        }
    }

    pub async fn show_text(
        &self,
        telegram: &TelegramClient,
        q_data: &str,
        msg: &Message,
        user_id: i64,
        text: &str,
        kb: Option<&InlineKeyboardMarkup>,
        restore_signed_origin: bool,
    ) -> Result<(), TelegramError> {
        let lock = self.user_lock(user_id);
        let _guard = lock.lock().await;
        let mut session = self.get(user_id);
        if session.is_none() && restore_signed_origin {
            session = self.restore_callback_session(q_data, msg, user_id);
        }
        let can_edit = session
            .as_ref()
            .map(|s| {
                s.form == SessionForm::Text
                    && s.chat_id == msg.chat.id
                    && s.message_ids.first() == Some(&msg.message_id)
            })
            .unwrap_or(false);
        if can_edit {
            match telegram
                .edit_message_text(msg.chat.id, msg.message_id, text, Some("HTML"), kb, true)
                .await
            {
                Ok(_) => {
                    self.clear_rank_state(user_id);
                    return Ok(());
                }
                Err(err) if err.is_not_modified() => {
                    self.clear_rank_state(user_id);
                    return Ok(());
                }
                Err(err) => {
                    tracing::debug!("原地编辑文本失败，降级发新删旧: {err}");
                }
            }
        }
        self.send_replace_locked(telegram, msg, user_id, SessionForm::Text, text, None, kb)
            .await
    }

    /// Rich-message counterpart of `show_text` (Bot API 10.1 `rich_message`).
    pub async fn show_rich(
        &self,
        telegram: &TelegramClient,
        q_data: &str,
        msg: &Message,
        user_id: i64,
        html: &str,
        kb: Option<&InlineKeyboardMarkup>,
        restore_signed_origin: bool,
    ) -> Result<(), TelegramError> {
        let lock = self.user_lock(user_id);
        let _guard = lock.lock().await;
        let mut session = self.get(user_id);
        if session.is_none() && restore_signed_origin {
            session = self.restore_callback_session(q_data, msg, user_id);
        }
        let can_edit = session
            .as_ref()
            .map(|s| {
                s.form == SessionForm::Rich
                    && s.chat_id == msg.chat.id
                    && s.message_ids.first() == Some(&msg.message_id)
            })
            .unwrap_or(false);
        if can_edit {
            match telegram
                .edit_message_rich_text(msg.chat.id, msg.message_id, html, kb)
                .await
            {
                Ok(_) => {
                    self.clear_rank_state(user_id);
                    return Ok(());
                }
                Err(err) if err.is_not_modified() => {
                    self.clear_rank_state(user_id);
                    return Ok(());
                }
                Err(err) => {
                    tracing::debug!("原地编辑富文本失败，降级发新删旧: {err}");
                }
            }
        }
        self.send_replace_locked(telegram, msg, user_id, SessionForm::Rich, html, None, kb)
            .await
    }

    pub async fn show_photo(
        &self,
        telegram: &TelegramClient,
        q_data: &str,
        msg: &Message,
        user_id: i64,
        photo: &PhotoInput,
        caption: &str,
        kb: Option<&InlineKeyboardMarkup>,
        restore_signed_origin: bool,
    ) -> Result<(), TelegramError> {
        let lock = self.user_lock(user_id);
        let _guard = lock.lock().await;
        let mut session = self.get(user_id);
        if session.is_none() && restore_signed_origin {
            session = self.restore_callback_session(q_data, msg, user_id);
        }
        let can_edit = session
            .as_ref()
            .map(|s| {
                s.form == SessionForm::Photo
                    && s.chat_id == msg.chat.id
                    && s.message_ids.first() == Some(&msg.message_id)
            })
            .unwrap_or(false);
        if can_edit {
            match telegram
                .edit_message_media_photo(
                    msg.chat.id,
                    msg.message_id,
                    photo.clone(),
                    caption,
                    Some("HTML"),
                    kb,
                )
                .await
            {
                Ok(_) => return Ok(()),
                Err(err) => tracing::debug!("原地编辑照片失败，降级发新删旧: {err}"),
            }
        }
        self.send_replace_locked(
            telegram,
            msg,
            user_id,
            SessionForm::Photo,
            caption,
            Some(photo),
            kb,
        )
        .await
    }

    pub async fn send_replace(
        &self,
        telegram: &TelegramClient,
        msg: &Message,
        user_id: i64,
        form: SessionForm,
        text: &str,
        photo: Option<&PhotoInput>,
        kb: Option<&InlineKeyboardMarkup>,
    ) -> Result<(), TelegramError> {
        let lock = self.user_lock(user_id);
        let _guard = lock.lock().await;
        self.send_replace_locked(telegram, msg, user_id, form, text, photo, kb)
            .await
    }

    async fn send_replace_locked(
        &self,
        telegram: &TelegramClient,
        msg: &Message,
        user_id: i64,
        form: SessionForm,
        text: &str,
        photo: Option<&PhotoInput>,
        kb: Option<&InlineKeyboardMarkup>,
    ) -> Result<(), TelegramError> {
        let mut actual_form = form;
        let form = if (form == SessionForm::Photo && photo.is_none())
            || (form == SessionForm::Rich && photo.is_some())
        {
            actual_form = SessionForm::Text;
            SessionForm::Text
        } else {
            form
        };
        let sent = if form == SessionForm::Rich {
            actual_form = SessionForm::Rich;
            match telegram.send_rich_message(msg.chat.id, text, kb).await {
                Ok(sent) => sent,
                Err(rich_err) => {
                    tracing::debug!("sendRichMessage 失败，降级为普通 HTML 消息: {rich_err}");
                    actual_form = SessionForm::Text;
                    telegram
                        .send_message(
                            msg.chat.id,
                            &crate::formatters::ui::rich_to_basic_html(text),
                            Some("HTML"),
                            kb,
                            true,
                        )
                        .await?
                }
            }
        } else if form == SessionForm::Photo {
            let photo = photo.unwrap();
            match telegram
                .send_photo(msg.chat.id, photo.clone(), text, Some("HTML"), kb)
                .await
            {
                Ok(sent) => sent,
                Err(err) => {
                    tracing::warn!("发送照片失败，降级为文本: {err}");
                    actual_form = SessionForm::Text;
                    telegram
                        .send_message(msg.chat.id, text, Some("HTML"), kb, true)
                        .await?
                }
            }
        } else {
            telegram
                .send_message(msg.chat.id, text, Some("HTML"), kb, true)
                .await?
        };
        let old = self.get(user_id);
        if let Some(old) = old {
            for message_id in old.message_ids {
                let _ = telegram.delete_message(old.chat_id, message_id).await;
            }
        }
        self.register(user_id, msg.chat.id, sent.message_id, actual_form);
        Ok(())
    }

    pub async fn delete_session(&self, telegram: &TelegramClient, user_id: i64) {
        let lock = self.user_lock(user_id);
        let _guard = lock.lock().await;
        let old = self.get(user_id);
        if let Some(old) = old {
            for message_id in old.message_ids {
                let _ = telegram.delete_message(old.chat_id, message_id).await;
            }
        }
        self.clear(user_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telegram::{Chat, InlineKeyboardButton};
    use serde_json::{Value, json};
    use std::sync::Mutex as StdMutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[derive(Clone, Debug)]
    struct Call {
        method: String,
        body: Value,
    }

    struct MockTelegram {
        base_url: String,
        calls: Arc<StdMutex<Vec<Call>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for MockTelegram {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    impl MockTelegram {
        async fn start(rich_fails: bool, edit_fails: bool) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let calls = Arc::new(StdMutex::new(Vec::new()));
            let calls_bg = calls.clone();
            let task = tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = listener.accept().await else {
                        break;
                    };
                    let calls = calls_bg.clone();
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
                        let len = headers
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                if k.eq_ignore_ascii_case("content-length") {
                                    v.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        while buf.len() < header_end + len {
                            let Ok(n) = stream.read(&mut chunk).await else {
                                return;
                            };
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                        }
                        let raw =
                            String::from_utf8_lossy(&buf[header_end..header_end + len]).to_string();
                        let body = serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null);
                        let first = headers.lines().next().unwrap_or("");
                        let path = first.split_whitespace().nth(1).unwrap_or("");
                        let method = path.rsplit('/').next().unwrap_or("").to_string();
                        calls.lock().unwrap().push(Call {
                            method: method.clone(),
                            body: body.clone(),
                        });
                        let response = match method.as_str() {
                            "sendRichMessage" if rich_fails => json!({
                                "ok": false,
                                "error_code": 400,
                                "description": "Rich messages disabled"
                            }),
                            "editMessageText" if edit_fails => json!({
                                "ok": false,
                                "error_code": 400,
                                "description": "Bad Request: message can't be edited"
                            }),
                            "editMessageText" | "sendMessage" | "sendRichMessage" | "sendPhoto" => {
                                let id = body
                                    .get("message_id")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(200);
                                json!({
                                    "ok": true,
                                    "result": {"message_id": id, "chat": {"id": body.get("chat_id").and_then(Value::as_i64).unwrap_or(0), "type": "private"}}
                                })
                            }
                            _ => json!({"ok": true, "result": true}),
                        };
                        let text = response.to_string();
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            text.len(),
                            text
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

        fn take(&self) -> Vec<Call> {
            std::mem::take(&mut *self.calls.lock().unwrap())
        }
    }

    fn callback_msg(message_id: i64, data: &str) -> Message {
        Message {
            message_id,
            chat: Chat {
                id: 42,
                chat_type: "private".to_string(),
                ..Default::default()
            },
            from: None,
            reply_markup: Some(InlineKeyboardMarkup::new(vec![vec![
                InlineKeyboardButton::callback("btn", data),
            ]])),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn show_rich_sends_rich_message_and_edits_in_place() {
        let mock = MockTelegram::start(false, false).await;
        let telegram = mock.client();
        let activity = ActivityManager::new();
        let msg = callback_msg(10, "q");
        activity
            .show_rich(&telegram, "q", &msg, 7, "<h3>T</h3>", None, false)
            .await
            .unwrap();
        let calls = mock.take();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].method, "sendRichMessage");
        assert_eq!(
            calls[0].body["rich_message"],
            json!({"html": "<h3>T</h3>", "skip_entity_detection": true})
        );
        assert_eq!(activity.get(7).unwrap().form, SessionForm::Rich);

        let sent_id = activity.get(7).unwrap().message_ids[0];
        // Same message edited in place via editMessageText + rich_message.
        let same = callback_msg(sent_id, "q");
        activity
            .show_rich(&telegram, "q", &same, 7, "<p>next</p>", None, false)
            .await
            .unwrap();
        let calls = mock.take();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].method, "editMessageText");
        assert_eq!(calls[0].body["chat_id"], 42);
        assert_eq!(calls[0].body["message_id"], sent_id);
        assert_eq!(
            calls[0].body["rich_message"],
            json!({"html": "<p>next</p>", "skip_entity_detection": true})
        );
        assert!(calls[0].body.get("text").is_none());
    }

    #[tokio::test]
    async fn show_rich_failed_edit_sends_new_and_deletes_old() {
        let mock = MockTelegram::start(false, true).await;
        let telegram = mock.client();
        let activity = ActivityManager::new();
        activity.register(7, 42, 10, SessionForm::Rich);
        let msg = callback_msg(10, "q");
        activity
            .show_rich(&telegram, "q", &msg, 7, "<h3>New</h3>", None, false)
            .await
            .unwrap();
        let calls = mock.take();
        let methods: Vec<&str> = calls.iter().map(|c| c.method.as_str()).collect();
        assert_eq!(
            methods,
            vec!["editMessageText", "sendRichMessage", "deleteMessage"]
        );
        assert_eq!(calls[0].body["message_id"], 10);
        assert_eq!(
            calls[1].body["rich_message"],
            json!({"html": "<h3>New</h3>", "skip_entity_detection": true})
        );
        assert_eq!(calls[2].body["message_id"], 10);
        let session = activity.get(7).unwrap();
        assert_eq!(session.form, SessionForm::Rich);
        assert_eq!(session.message_ids, vec![200]);
    }

    #[tokio::test]
    async fn show_rich_degrades_to_basic_html_when_rich_send_fails() {
        let mock = MockTelegram::start(true, false).await;
        let telegram = mock.client();
        let activity = ActivityManager::new();
        let msg = callback_msg(10, "q");
        activity
            .show_rich(
                &telegram,
                "q",
                &msg,
                7,
                "<h3>Title</h3><p>Body</p><footer>foot</footer>",
                None,
                false,
            )
            .await
            .unwrap();
        let calls = mock.take();
        let methods: Vec<&str> = calls.iter().map(|c| c.method.as_str()).collect();
        assert_eq!(methods, vec!["sendRichMessage", "sendMessage"]);
        let text = calls[1].body["text"].as_str().unwrap();
        assert!(text.contains("<b>Title</b>"), "{text}");
        assert!(text.contains("<i>foot</i>"), "{text}");
        assert!(!text.contains("<h3"), "{text}");
        assert!(!text.contains("<p>"), "{text}");
        assert!(!text.contains("<footer>"), "{text}");
        assert_eq!(calls[1].body["parse_mode"], "HTML");
        assert_eq!(activity.get(7).unwrap().form, SessionForm::Text);
    }

    #[tokio::test]
    async fn send_replace_rich_with_photo_treated_as_text() {
        let mock = MockTelegram::start(false, false).await;
        let telegram = mock.client();
        let activity = ActivityManager::new();
        let msg = callback_msg(10, "q");
        let photo = PhotoInput::Url("https://example.com/a.jpg".to_string());
        activity
            .send_replace(
                &telegram,
                &msg,
                7,
                SessionForm::Rich,
                "<h3>T</h3>",
                Some(&photo),
                None,
            )
            .await
            .unwrap();
        let calls = mock.take();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].method, "sendMessage");
        assert_eq!(calls[0].body["html"].as_str(), None);
        assert_eq!(activity.get(7).unwrap().form, SessionForm::Text);
    }

    #[tokio::test]
    async fn restore_callback_session_detects_forms() {
        let activity = ActivityManager::new();
        let rich_msg = Message {
            rich_message: Some(json!({"html": "<h3>x</h3>"})),
            ..callback_msg(10, "q")
        };
        let restored = activity
            .restore_callback_session("q", &rich_msg, 7)
            .unwrap();
        assert_eq!(restored.form, SessionForm::Rich);

        let text_msg = Message {
            text: Some("hi".to_string()),
            ..callback_msg(11, "q")
        };
        let restored = activity
            .restore_callback_session("q", &text_msg, 8)
            .unwrap();
        assert_eq!(restored.form, SessionForm::Text);

        let photo_msg = Message {
            photo: Some(vec![crate::telegram::PhotoSize {
                file_id: "f".to_string(),
                width: 1,
                height: 1,
                file_size: None,
            }]),
            rich_message: Some(json!({"html": "x"})),
            text: Some("cap".to_string()),
            ..callback_msg(12, "q")
        };
        let restored = activity
            .restore_callback_session("q", &photo_msg, 9)
            .unwrap();
        assert_eq!(restored.form, SessionForm::Photo);

        // rich_message takes precedence over plain text.
        let both = Message {
            rich_message: Some(json!({"html": "x"})),
            text: Some("hi".to_string()),
            ..callback_msg(13, "q")
        };
        let restored = activity.restore_callback_session("q", &both, 10).unwrap();
        assert_eq!(restored.form, SessionForm::Rich);

        let empty = callback_msg(14, "q");
        assert!(activity.restore_callback_session("q", &empty, 11).is_none());
        assert!(
            activity
                .restore_callback_session("other", &empty, 11)
                .is_none()
        );
    }
}
