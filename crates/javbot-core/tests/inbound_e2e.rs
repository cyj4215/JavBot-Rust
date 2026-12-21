use javbot_core::activity::ActivityManager;
use javbot_core::app::AppState;
use javbot_core::cache::TtlCache;
use javbot_core::callback::CallbackStore;
use javbot_core::config::BotConfig;
use javbot_core::db::{FavoritesManager, SearchCacheManager};
use javbot_core::handlers::common::dispatch_update;
use javbot_core::image_cache::CoverCache;
use javbot_core::models::ActorSearchResult;
use javbot_core::services::ActressService;
use javbot_core::telegram::{
    CallbackQuery, Chat, InlineKeyboardButton, InlineKeyboardMarkup, Message, TelegramClient,
    Update, User,
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

#[derive(Clone, Debug)]
struct MockCall {
    method: String,
    body: Value,
}

struct MockTelegram {
    addr: SocketAddr,
    calls: Arc<Mutex<Vec<MockCall>>>,
    task: JoinHandle<()>,
}

impl MockTelegram {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let next_id = Arc::new(AtomicI64::new(1));
        let calls_bg = calls.clone();
        let next_bg = next_id.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let calls = calls_bg.clone();
                let next_id = next_bg.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let header_end;
                    loop {
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let headers_text = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let content_length = headers_text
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
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let raw =
                        String::from_utf8_lossy(&buf[header_end..header_end + content_length])
                            .to_string();
                    let body = serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null);
                    let first_line = headers_text.lines().next().unwrap_or("");
                    let path = first_line.split_whitespace().nth(1).unwrap_or("");
                    let method = path.rsplit('/').next().unwrap_or("").to_string();
                    calls.lock().push(MockCall {
                        method: method.clone(),
                        body: body.clone(),
                    });
                    let message = |id: i64| {
                        json!({
                            "message_id": id,
                            "chat": {"id": body.get("chat_id").and_then(Value::as_i64).unwrap_or(0), "type": "private"},
                            "text": body.get("text").cloned().unwrap_or(Value::Null),
                            "caption": body.get("caption").cloned().unwrap_or(Value::Null)
                        })
                    };
                    let result = match method.as_str() {
                        "sendMessage"
                        | "sendPhoto"
                        | "editMessageText"
                        | "editMessageCaption"
                        | "editMessageMedia"
                        | "editMessageReplyMarkup"
                        | "sendDocument" => {
                            let id = body
                                .get("message_id")
                                .and_then(Value::as_i64)
                                .unwrap_or_else(|| next_id.fetch_add(1, Ordering::SeqCst));
                            message(id)
                        }
                        "sendMediaGroup" => {
                            let id1 = next_id.fetch_add(1, Ordering::SeqCst);
                            let id2 = next_id.fetch_add(1, Ordering::SeqCst);
                            json!([message(id1), message(id2)])
                        }
                        _ => json!(true),
                    };
                    let response = json!({"ok": true, "result": result}).to_string();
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
        Self { addr, calls, task }
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn take(&self) -> Vec<MockCall> {
        std::mem::take(&mut *self.calls.lock())
    }
}

impl Drop for MockTelegram {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn test_config(dir: &TempDir) -> BotConfig {
    BotConfig {
        token: "test-token".to_string(),
        proxy_addr: String::new(),
        sqlite_path: dir.path().join("javbot.db").to_string_lossy().into_owned(),
        latest_limit: 5,
        top_limit: 5,
        send_latest_covers: true,
        latest_cover_limit: 3,
        magnet_limit: 5,
        magnet_timeout: 20,
        magnet_cache_ttl: 300,
        magnet_source_timeout: 8,
        magnet_total_timeout: 18,
        magnet_stale_ttl: 86400,
        profile_cache_ttl: 1800,
        uncensored: false,
        allowed_user_ids: HashSet::new(),
        push_check_interval: 3600,
        push_enabled_global: false,
        push_batch_delay: 5,
        push_digest_enabled: true,
        push_digest_interval: 86400,
        push_magnet_check_interval: 14400,
        push_magnet_watch_ttl: 604800,
        push_quiet_enabled: true,
        push_quiet_start: 23,
        push_quiet_end: 8,
        display_tz: "Asia/Tokyo".to_string(),
        admin_user_id: Some(1001),
        log_level: "INFO".to_string(),
        i18n_default_language: "zh_CN".to_string(),
        rank_limit_default: 20,
        rank_page_default: 1,
        rank_cache_ttl: 900,
        rank_feature_avatars: false,
        rank_avatar_limit: 3,
    }
}

async fn test_state(mock: &MockTelegram, dir: &TempDir) -> Arc<AppState> {
    let config = test_config(dir);
    let favorites = Arc::new(FavoritesManager::create(&config.sqlite_path).await.unwrap());
    let search_cache = Arc::new(
        SearchCacheManager::create(&config.sqlite_path)
            .await
            .unwrap(),
    );
    let service = ActressService::new(&config).unwrap();
    let callback = Arc::new(CallbackStore::new(604800, dir.path().join("callbacks.json")).unwrap());
    let telegram = TelegramClient::new("test-token", "")
        .unwrap()
        .with_base_url(mock.base_url());
    let cover_cache = Arc::new(CoverCache::new(dir.path().join("covers"), 1_000_000, 10));
    let start_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    Arc::new(AppState {
        config: Arc::new(config),
        service,
        favorites,
        search_cache,
        callback,
        telegram,
        activity: Arc::new(ActivityManager::new()),
        cover_cache,
        start_time: Instant::now(),
        start_unix,
    })
}

fn user(id: i64) -> User {
    User {
        id,
        is_bot: false,
        first_name: "Tester".to_string(),
        last_name: None,
        username: Some("tester".to_string()),
        language_code: Some("en".to_string()),
    }
}

fn message_update(
    update_id: i64,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
    text: &str,
) -> Update {
    Update {
        update_id,
        message: Some(Message {
            message_id,
            chat: Chat {
                id: chat_id,
                chat_type: "private".to_string(),
                ..Default::default()
            },
            from: Some(user(user_id)),
            text: Some(text.to_string()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn callback_update(
    update_id: i64,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
    data: &str,
    reply_markup: Option<InlineKeyboardMarkup>,
) -> Update {
    Update {
        update_id,
        callback_query: Some(CallbackQuery {
            id: format!("cb-{update_id}"),
            from: user(user_id),
            message: Some(Message {
                message_id,
                chat: Chat {
                    id: chat_id,
                    chat_type: "private".to_string(),
                    ..Default::default()
                },
                from: None,
                text: Some("menu".to_string()),
                reply_markup,
                ..Default::default()
            }),
            data: Some(data.to_string()),
        }),
        ..Default::default()
    }
}

fn has_method(calls: &[MockCall], method: &str) -> bool {
    calls.iter().any(|c| c.method == method)
}

#[tokio::test]
async fn inbound_commands_and_callbacks_use_telegram_api_and_persist_state() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;

    // /start: sendMessage, auto-detect client language (en) and persist it.
    let handled = dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/start")).await;
    assert!(handled);
    let calls = mock.take();
    assert!(has_method(&calls, "sendMessage"), "calls={calls:?}");
    let start_text = calls
        .iter()
        .find(|c| c.method == "sendMessage")
        .and_then(|c| c.body.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(start_text.contains("JavBot"), "start text={start_text}");
    assert_eq!(
        state.favorites.peek_user_language(1001).await.as_deref(),
        Some("en_US")
    );

    // /help: sends a new text page and deletes the old active session message.
    dispatch_update(state.clone(), message_update(2, 1001, 1001, 2, "/help")).await;
    let calls = mock.take();
    assert!(has_method(&calls, "sendMessage"), "calls={calls:?}");
    assert!(has_method(&calls, "deleteMessage"), "calls={calls:?}");

    // nav:page:settings edits the active session message in place.
    let q_msg_id = 2;
    dispatch_update(
        state.clone(),
        callback_update(3, 1001, 1001, q_msg_id, "nav:page:settings", None),
    )
    .await;
    let calls = mock.take();
    assert!(has_method(&calls, "answerCallbackQuery"), "calls={calls:?}");
    assert!(has_method(&calls, "editMessageText"), "calls={calls:?}");
    let edited = calls
        .iter()
        .find(|c| c.method == "editMessageText")
        .unwrap();
    assert_eq!(
        edited.body.get("message_id").and_then(Value::as_i64),
        Some(q_msg_id)
    );

    // lang:ja_JP callback changes language and edits the settings message.
    dispatch_update(
        state.clone(),
        callback_update(4, 1001, 1001, q_msg_id, "lang:ja_JP", None),
    )
    .await;
    let calls = mock.take();
    assert!(has_method(&calls, "answerCallbackQuery"), "calls={calls:?}");
    assert!(has_method(&calls, "editMessageText"), "calls={calls:?}");
    assert_eq!(
        state.favorites.peek_user_language(1001).await.as_deref(),
        Some("ja_JP")
    );

    // pushmode:off callback persists push mode.
    dispatch_update(
        state.clone(),
        callback_update(5, 1001, 1001, q_msg_id, "pushmode:off", None),
    )
    .await;
    let calls = mock.take();
    assert!(has_method(&calls, "answerCallbackQuery"), "calls={calls:?}");
    assert!(has_method(&calls, "editMessageText"), "calls={calls:?}");
    assert_eq!(
        state.favorites.get_push_settings(1001).await.push_mode,
        "off"
    );

    // Signed action token: copymagnet sends a code block and answers the callback.
    let token = state
        .callback
        .act_callback_data("copymagnet", "magnet:?xt=urn:btih:TEST");
    dispatch_update(
        state.clone(),
        callback_update(6, 1001, 1001, q_msg_id, &token, None),
    )
    .await;
    let calls = mock.take();
    assert!(has_method(&calls, "answerCallbackQuery"), "calls={calls:?}");
    let sent = calls
        .iter()
        .find(|c| c.method == "sendMessage")
        .expect("copy magnet reply");
    let text = sent.body.get("text").and_then(Value::as_str).unwrap_or("");
    assert!(text.contains("magnet:?xt=urn:btih:TEST"), "text={text}");

    // Legacy callback: alert explaining the button is expired.
    dispatch_update(
        state.clone(),
        callback_update(7, 1001, 1001, q_msg_id, "menu:old", None),
    )
    .await;
    let calls = mock.take();
    let answer = calls
        .iter()
        .find(|c| c.method == "answerCallbackQuery")
        .expect("legacy answer");
    assert_eq!(
        answer.body.get("show_alert").and_then(Value::as_bool),
        Some(true)
    );

    // Commands that must work without external network.
    for (offset, text) in [
        (10, "/myfav"),
        (11, "/history"),
        (12, "/stats"),
        (13, "/push"),
        (14, "/exportfav"),
        (15, "/favlatest"),
        (16, "/admin"),
        (17, "/language en_US"),
        (18, "/fav"),
        (19, "/unfav"),
        (20, "/s"),
        (21, "/search"),
    ] {
        dispatch_update(
            state.clone(),
            message_update(offset, 1001, 1001, offset, text),
        )
        .await;
        let calls = mock.take();
        assert!(
            has_method(&calls, "sendMessage") || has_method(&calls, "editMessageText"),
            "command {text} produced no reply: {calls:?}"
        );
    }
    assert_eq!(
        state.favorites.peek_user_language(1001).await.as_deref(),
        Some("en_US")
    );
    assert_eq!(
        state.favorites.get_push_settings(1001).await.push_mode,
        "off"
    );

    // Non-command text with an AV code is routed to magnet search; keep this
    // test network-free by checking a command-like path only above. The live
    // probe covers external magnet/profile calls.
    let _ = ActorSearchResult::default();
    let _ = TtlCache::new(64, 30, None, None);
    let _ = InlineKeyboardButton::callback("x", "y");
    let _ = json!({});
}
