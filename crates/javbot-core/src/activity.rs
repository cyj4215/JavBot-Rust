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
        let form = if form == SessionForm::Photo && photo.is_none() {
            SessionForm::Text
        } else {
            form
        };
        let sent = if form == SessionForm::Photo {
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
