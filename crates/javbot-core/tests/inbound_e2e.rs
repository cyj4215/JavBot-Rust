use javbot_core::activity::ActivityManager;
use javbot_core::app::AppState;
use javbot_core::cache::TtlCache;
use javbot_core::callback::CallbackStore;
use javbot_core::config::BotConfig;
use javbot_core::db::{FavoritesManager, SearchCacheManager};
use javbot_core::handlers::common::dispatch_update;
use javbot_core::handlers::push::check_and_send_digests;
use javbot_core::handlers::report::check_and_send_report;
use javbot_core::image_cache::CoverCache;
use javbot_core::models::{ActorSearchResult, MergedWork};
use javbot_core::services::ActressService;
use javbot_core::telegram::{
    CallbackQuery, Chat, InlineKeyboardButton, InlineKeyboardMarkup, Message, TelegramClient,
    Update, User,
};
use javbot_core::util::text::normalize_name;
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
                            let mut msg = message(id);
                            // Echo the rich payload and keyboard so callback session
                            // restore can detect `rich_message` on edited rich cards.
                            if let Some(rich) = body.get("rich_message") {
                                msg["rich_message"] = rich.clone();
                            }
                            if let Some(markup) = body.get("reply_markup") {
                                msg["reply_markup"] = markup.clone();
                            }
                            msg
                        }
                        "sendRichMessage" => {
                            let id = next_id.fetch_add(1, Ordering::SeqCst);
                            let mut msg = message(id);
                            msg["rich_message"] = body
                                .get("rich_message")
                                .cloned()
                                .unwrap_or_else(|| json!({"html": ""}));
                            if let Some(markup) = body.get("reply_markup") {
                                msg["reply_markup"] = markup.clone();
                            }
                            msg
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
        // Fast-failing local proxy: e2e never reaches the network (offline fallbacks).
        proxy_addr: "http://127.0.0.1:1".to_string(),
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
    test_state_with_config(mock, dir, config).await
}

async fn test_state_with_config(
    mock: &MockTelegram,
    dir: &TempDir,
    config: BotConfig,
) -> Arc<AppState> {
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

fn button_rows(call: &MockCall) -> Vec<Vec<(String, String)>> {
    call.body
        .get("reply_markup")
        .and_then(|value| value.get("inline_keyboard"))
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_array)
                .map(|row| {
                    row.iter()
                        .filter_map(|button| {
                            let text = button.get("text").and_then(Value::as_str)?.to_string();
                            let data = button
                                .get("callback_data")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            Some((text, data))
                        })
                        .collect()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Extract the rich HTML body of a `sendRichMessage` / rich `editMessageText` call.
fn rich_html(call: &MockCall) -> String {
    call.body
        .get("rich_message")
        .and_then(|value| value.get("html"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn is_rich_send(call: &MockCall) -> bool {
    call.method == "sendRichMessage"
}

fn find_rich_send(calls: &[MockCall]) -> Option<&MockCall> {
    calls.iter().find(|call| is_rich_send(call))
}

fn find_rich_edit(calls: &[MockCall]) -> Option<&MockCall> {
    calls
        .iter()
        .find(|call| call.method == "editMessageText" && call.body.get("rich_message").is_some())
}

/// Extract the plain HTML body of a `sendMessage` / `editMessageText` call.
fn html_text(call: &MockCall) -> String {
    call.body
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn is_plain_send(call: &MockCall) -> bool {
    call.method == "sendMessage"
        && call.body.get("parse_mode").and_then(Value::as_str) == Some("HTML")
}

fn find_plain_send(calls: &[MockCall]) -> Option<&MockCall> {
    calls.iter().find(|call| is_plain_send(call))
}

fn find_plain_edit(calls: &[MockCall]) -> Option<&MockCall> {
    calls.iter().find(|call| {
        call.method == "editMessageText"
            && call.body.get("parse_mode").and_then(Value::as_str) == Some("HTML")
            && call.body.get("rich_message").is_none()
    })
}

fn assert_keyboard(call: &MockCall, expected: &[&[(&str, &str)]]) {
    let actual = button_rows(call);
    let expected: Vec<Vec<(String, String)>> = expected
        .iter()
        .map(|row| {
            row.iter()
                .map(|(label, data)| ((*label).to_string(), (*data).to_string()))
                .collect()
        })
        .collect();
    assert_eq!(actual, expected, "keyboard rows mismatch");
}

#[tokio::test]
async fn inbound_commands_and_callbacks_use_telegram_api_and_persist_state() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;

    // /start: sendRichMessage, auto-detect client language (en) and persist it.
    let handled = dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/start")).await;
    assert!(handled);
    let calls = mock.take();
    assert!(has_method(&calls, "sendRichMessage"), "calls={calls:?}");
    let start_call = find_rich_send(&calls).expect("start rich reply");
    let start_text = rich_html(start_call);
    assert!(
        start_text.starts_with("<h3>🏠 MAIN MENU</h3>"),
        "start text={start_text}"
    );
    assert!(
        start_text.contains("<p>👋 Welcome back."),
        "start text={start_text}"
    );
    assert!(
        !start_text.contains("JavBot"),
        "welcome no longer carries a title: {start_text}"
    );
    assert!(!start_text.contains("〔"), "no shelf tag: {start_text}");
    assert_eq!(
        start_call.body["rich_message"]["skip_entity_detection"],
        json!(true)
    );
    assert_eq!(
        state.favorites.peek_user_language(1001).await.as_deref(),
        Some("en_US")
    );

    // /help: sends a new rich page and deletes the old active session message.
    dispatch_update(state.clone(), message_update(2, 1001, 1001, 2, "/help")).await;
    let calls = mock.take();
    assert!(has_method(&calls, "sendRichMessage"), "calls={calls:?}");
    assert!(has_method(&calls, "deleteMessage"), "calls={calls:?}");
    let help_msg_id = state
        .activity
        .get(1001)
        .and_then(|session| session.message_ids.first().copied())
        .expect("help session");

    // nav:page:settings edits the active session message in place via rich_message.
    let q_msg_id = help_msg_id;
    dispatch_update(
        state.clone(),
        callback_update(3, 1001, 1001, q_msg_id, "nav:page:settings", None),
    )
    .await;
    let calls = mock.take();
    assert!(has_method(&calls, "answerCallbackQuery"), "calls={calls:?}");
    let edited = find_rich_edit(&calls).expect("rich settings edit");
    assert_eq!(
        edited.body.get("message_id").and_then(Value::as_i64),
        Some(q_msg_id)
    );
    assert!(
        edited.body.get("text").is_none(),
        "rich edit must not carry text"
    );
    let settings_html = rich_html(edited);
    assert!(
        settings_html.starts_with("<h3>⚙️ Settings</h3>"),
        "{settings_html}"
    );
    assert!(
        !calls.iter().any(|c| c.method == "sendMessage"),
        "settings should edit in place: {calls:?}"
    );

    // lang:ja_JP callback changes language and edits the settings message (rich).
    dispatch_update(
        state.clone(),
        callback_update(4, 1001, 1001, q_msg_id, "lang:ja_JP", None),
    )
    .await;
    let calls = mock.take();
    assert!(has_method(&calls, "answerCallbackQuery"), "calls={calls:?}");
    let edited = find_rich_edit(&calls).expect("rich settings edit after lang");
    assert!(
        rich_html(edited).starts_with("<h3>⚙️ 設定</h3>"),
        "{:?}",
        rich_html(edited)
    );
    assert_eq!(
        state.favorites.peek_user_language(1001).await.as_deref(),
        Some("ja_JP")
    );

    // pushmode:off callback persists push mode and edits the settings message (rich).
    dispatch_update(
        state.clone(),
        callback_update(5, 1001, 1001, q_msg_id, "pushmode:off", None),
    )
    .await;
    let calls = mock.take();
    assert!(has_method(&calls, "answerCallbackQuery"), "calls={calls:?}");
    let edited = find_rich_edit(&calls).expect("rich settings edit after pushmode");
    assert!(
        rich_html(edited).contains("<h3>⚙️ 設定</h3>"),
        "{:?}",
        rich_html(edited)
    );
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
            has_method(&calls, "sendMessage")
                || has_method(&calls, "sendRichMessage")
                || has_method(&calls, "editMessageText"),
            "command {text} produced no reply: {calls:?}"
        );
        match text {
            "/stats" | "/push" | "/admin" | "/s" => {
                if text == "/admin" {
                    let sent = find_plain_send(&calls).unwrap_or_else(|| {
                        panic!("{text} should send a plain HTML card: {calls:?}")
                    });
                    let html = html_text(sent);
                    assert!(html.starts_with("<b>🩺 健康状态</b>"), "{html}");
                    assert!(
                        !html.contains("<h3>") && !html.contains("<h4>") && !html.contains("<p>"),
                        "{html}"
                    );
                } else {
                    assert!(
                        has_method(&calls, "sendRichMessage"),
                        "{text} should send a rich card: {calls:?}"
                    );
                }
            }
            _ => {}
        }
    }
    assert_eq!(
        state.favorites.peek_user_language(1001).await.as_deref(),
        Some("en_US")
    );
    assert_eq!(
        state.favorites.get_push_settings(1001).await.push_mode,
        "off"
    );

    // /admin is private-chat only: group invocations must be ignored silently.
    let mut group_admin = message_update(30, 1001, -1001, 30, "/admin");
    group_admin.message.as_mut().unwrap().chat.chat_type = "group".to_string();
    dispatch_update(state.clone(), group_admin).await;
    let calls = mock.take();
    assert!(
        calls.is_empty(),
        "admin in group must be ignored: {calls:?}"
    );

    // Non-command text with an AV code is routed to magnet search; keep this
    // test network-free by checking a command-like path only above. The live
    // probe covers external magnet/profile calls.
    let _ = ActorSearchResult::default();
    let _ = TtlCache::new(64, 30, None, None);
    let _ = InlineKeyboardButton::callback("x", "y");
    let _ = json!({});
}

#[tokio::test]
async fn report_skips_users_who_disabled_push() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let mut config = test_config(&dir);
    config.push_enabled_global = true;
    config.push_quiet_enabled = false;
    let state = test_state_with_config(&mock, &dir, config).await;
    state.favorites.sync_user(1001, None, None, None).await;
    assert!(
        state
            .favorites
            .add_favorite(1001, "Actress", None, None)
            .await
    );
    assert!(state.favorites.set_push_mode(1001, "off").await);
    let key = normalize_name("Actress");
    let cached = json!({
        "_cache_schema": 4,
        "found": false,
        "query": "Actress"
    });
    assert!(
        state
            .search_cache
            .set_profile(&key, "", 5, 5, false, &cached, 1800)
            .await
    );
    check_and_send_report(&state).await;
    let calls = mock.take();
    assert!(calls.is_empty(), "push-off report calls: {calls:?}");
}

#[tokio::test]
async fn digest_delivers_favorite_and_series_works_as_index_card() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let mut config = test_config(&dir);
    config.push_enabled_global = true;
    config.push_quiet_enabled = false;
    config.push_digest_enabled = true;
    let state = test_state_with_config(&mock, &dir, config).await;
    state.favorites.sync_user(1001, None, None, None).await;
    assert!(
        state
            .favorites
            .add_favorite(1001, "三上悠亜", None, None)
            .await
    );
    assert!(
        state
            .favorites
            .subscribe_series(1001, "javdb:rY2v", "VR BEST")
            .await
    );
    assert!(state.favorites.set_push_mode(1001, "digest").await);
    let favorite_work = MergedWork {
        id: "SSIS-999".into(),
        title: "New Release Title".into(),
        date: "2026-12-20".into(),
        ..Default::default()
    };
    let series_work = MergedWork {
        id: "SIRO-5795".into(),
        title: "Debut Story".into(),
        date: "2026-12-20".into(),
        ..Default::default()
    };
    assert!(
        state
            .favorites
            .enqueue_push_work(
                1001,
                "SSIS-999",
                "favorite",
                "三上悠亜",
                "digest",
                Some(&favorite_work),
            )
            .await
    );
    assert!(
        state
            .favorites
            .enqueue_push_work(
                1001,
                "SIRO-5795",
                "series",
                "javdb:rY2v",
                "digest",
                Some(&series_work),
            )
            .await
    );

    check_and_send_digests(&state).await;
    let calls = mock.take();
    let sent: Vec<&MockCall> = calls.iter().filter(|call| is_plain_send(call)).collect();
    assert_eq!(
        sent.len(),
        1,
        "digest should be one plain HTML message: {calls:?}"
    );
    assert!(
        calls.iter().all(|call| call.method != "sendRichMessage"),
        "digest must not use sendRichMessage: {calls:?}"
    );
    let body = &sent[0].body;
    let text = html_text(sent[0]);
    assert!(text.starts_with("<b>📬 今日新作 · 2 部</b>"), "text={text}");
    assert!(!text.contains("〔"), "no shelf tag: {text}");
    assert!(
        text.contains("<i>📅 ") && text.contains("👩 1 位女优 · 📺 1 个系列"),
        "text={text}"
    );
    assert!(text.contains("三上悠亜"), "text={text}");
    assert!(text.contains("📺 系列 · VR BEST"), "text={text}");
    assert!(text.contains("<code>SSIS-999</code>"), "text={text}");
    assert!(text.contains("<code>SIRO-5795</code>"), "text={text}");
    assert!(
        text.contains("<b>01</b>  <b>👩 三上悠亜</b>\n🎬 <code>SSIS-999</code>"),
        "group block: {text}"
    );
    assert!(
        text.contains("<b>02</b>  <b>📺 系列 · VR BEST</b>\n🎬 <code>SIRO-5795</code>"),
        "group block: {text}"
    );
    assert!(
        text.ends_with("<i>💡 点按下方「磁力 番号」查看链接。</i>"),
        "footer hint: {text}"
    );
    assert!(
        !text.contains("<h3>") && !text.contains("<footer>") && !text.contains("<p>"),
        "digest must be plain HTML: {text}"
    );
    assert!(
        !text.contains("magnet:?xt="),
        "digest must not paste raw links: {text}"
    );
    let rows = body
        .get("reply_markup")
        .and_then(|value| value.get("inline_keyboard"))
        .and_then(Value::as_array)
        .expect("digest keyboard");
    assert_eq!(rows.len(), 2, "magnet row + footer: {rows:?}");
    let magnet_row = rows[0].as_array().expect("magnet buttons");
    assert_eq!(magnet_row.len(), 2);
    assert_eq!(
        magnet_row[0].get("text").and_then(Value::as_str),
        Some("🧲 磁力 SSIS-999")
    );
    assert_eq!(
        magnet_row[1].get("text").and_then(Value::as_str),
        Some("🧲 磁力 SIRO-5795")
    );
    let footer: Vec<(Option<&str>, Option<&str>)> = rows[1]
        .as_array()
        .expect("footer")
        .iter()
        .map(|button| {
            (
                button.get("text").and_then(Value::as_str),
                button.get("callback_data").and_then(Value::as_str),
            )
        })
        .collect();
    assert_eq!(
        footer,
        vec![
            (Some("⭐ 收藏"), Some("hub:collection")),
            (Some("主菜单"), Some("nav:page:menu")),
        ]
    );
    assert!(state.favorites.is_work_seen(1001, "SSIS-999").await);
    assert!(state.favorites.is_work_seen(1001, "SIRO-5795").await);
}

#[tokio::test]
async fn series_command_lists_and_unsubscribes() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;
    assert!(
        state
            .favorites
            .subscribe_series(1001, "S1", "Series One")
            .await
    );
    dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/series")).await;
    let calls = mock.take();
    let sent = find_rich_send(&calls).expect("series rich list reply");
    let text = rich_html(sent);
    assert!(text.contains("Series One"), "text={text}");
    assert!(text.starts_with("<h3>"), "text={text}");
    assert!(!text.contains("〔"), "text={text}");

    let token = state
        .callback
        .act_callback_data("unsubseries", "S1|Series One|list");
    dispatch_update(
        state.clone(),
        callback_update(2, 1001, 1001, 1, &token, None),
    )
    .await;
    let calls = mock.take();
    assert!(!calls.is_empty(), "unsubscribe produced no reply");
    assert!(!state.favorites.is_series_subscribed(1001, "S1").await);
}

#[tokio::test]
async fn command_pages_replace_active_session() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;
    dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/start")).await;
    let _ = mock.take();
    for (idx, command) in ["/stats", "/language", "/push", "/admin"]
        .iter()
        .enumerate()
    {
        let update_id = 2 + idx as i64;
        dispatch_update(
            state.clone(),
            message_update(update_id, 1001, 1001, update_id, command),
        )
        .await;
        let calls = mock.take();
        if *command == "/admin" {
            assert!(
                has_method(&calls, "sendMessage"),
                "{command} should send a plain HTML card: {calls:?}"
            );
        } else {
            assert!(
                has_method(&calls, "sendRichMessage"),
                "{command}: {calls:?}"
            );
        }
        assert!(
            has_method(&calls, "deleteMessage"),
            "{command} should replace the active session: {calls:?}"
        );
    }
}

#[tokio::test]
async fn home_settings_and_hub_callbacks_cover_all_features() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;
    dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/start")).await;
    let calls = mock.take();
    let start_call = find_rich_send(&calls).expect("start rich reply");
    let markup = start_call
        .body
        .get("reply_markup")
        .and_then(|value| value.get("inline_keyboard"))
        .and_then(Value::as_array)
        .expect("menu keyboard");
    let callbacks: Vec<&str> = markup
        .iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|button| button.get("callback_data").and_then(Value::as_str))
        .collect();
    assert_eq!(
        markup.len(),
        2,
        "main menu should be a balanced 2x2 grid: {callbacks:?}"
    );
    assert_keyboard(
        start_call,
        &[
            &[
                ("🔍 Search Actress", "nav:page:search"),
                ("🧭 Discover", "hub:discover"),
            ],
            &[
                ("⭐ Collection", "hub:collection"),
                ("⚙️ Settings", "nav:page:settings"),
            ],
        ],
    );
    for retired in [
        "nav:page:magnet",
        "nav:page:rank:page:1",
        "nav:page:rookie:page:1",
        "nav:page:favlist:page:1:sort:date",
        "hub:favlatest",
        "hub:series",
        "nav:page:hist:page:1",
        "nav:page:help",
    ] {
        assert!(
            !callbacks.contains(&retired),
            "main menu should not expose {retired}: {callbacks:?}"
        );
    }
    // Search Actress is the single primary action; other entries stay default.
    let start_rows = start_call.body["reply_markup"]["inline_keyboard"]
        .as_array()
        .expect("menu rows");
    assert_eq!(start_rows[0][0]["style"], json!("primary"));
    assert!(start_rows[0][0].get("disabled").is_none());
    for button in start_rows
        .iter()
        .flat_map(|row| row.as_array().unwrap().iter())
        .filter(|button| button.get("callback_data") != Some(&json!("nav:page:search")))
    {
        assert!(
            button.get("style").is_none() && button.get("disabled").is_none(),
            "unexpected style on menu button: {button}"
        );
    }

    let (settings_text, settings_kb) =
        javbot_core::handlers::common::settings_view(&state, 1001, "en_US").await;
    assert!(
        settings_text.starts_with("<h3>⚙️ Settings</h3>"),
        "settings text={settings_text}"
    );
    assert!(
        settings_text.contains("<b>Language</b>") && settings_text.contains("<br>"),
        "settings text={settings_text}"
    );
    assert!(
        settings_text.contains("<footer>"),
        "settings text={settings_text}"
    );
    assert!(
        !settings_text.contains("〔"),
        "settings text={settings_text}"
    );
    assert!(
        !settings_text.contains("<p><p>") && !settings_text.contains("</p></p>"),
        "settings must not nest paragraphs: {settings_text}"
    );
    // Multi-line push hint keeps its italic and breaks lines with <br>.
    assert!(
        settings_text.contains(
            "<p><i>💡 Instant: notify as soon as a new work appears<br>Daily digest: one combined message per day (favorites and series)<br>While push is on, a 3-day favorites report is sent every 3 days</i></p>"
        ),
        "settings push hint lines: {settings_text}"
    );
    let settings_rows: Vec<Vec<(String, Option<String>, bool)>> = settings_kb
        .inline_keyboard
        .iter()
        .map(|row| {
            row.iter()
                .map(|button| {
                    (
                        button.text.clone(),
                        button.callback_data.clone(),
                        button.disabled.is_some(),
                    )
                })
                .collect()
        })
        .collect();
    assert_eq!(
        settings_rows,
        vec![
            vec![
                ("中文".to_string(), Some("lang:zh_CN".to_string()), false),
                // Active language: disabled, no callback_data, success style.
                ("English".to_string(), None, true),
                ("日本語".to_string(), Some("lang:ja_JP".to_string()), false),
            ],
            vec![
                // Active push mode: disabled, no callback_data, success style.
                ("⚡ Instant".to_string(), None, true),
                (
                    "📬 Daily digest".to_string(),
                    Some("pushmode:digest".to_string()),
                    false
                ),
                (
                    "🔕 Off".to_string(),
                    Some("pushmode:off".to_string()),
                    false
                ),
            ],
            vec![
                (
                    "📊 Usage Stats".to_string(),
                    Some("hub:stats".to_string()),
                    false
                ),
                (
                    "📖 Help".to_string(),
                    Some("nav:page:help".to_string()),
                    false
                ),
            ],
            vec![(
                "Main Menu".to_string(),
                Some("nav:page:menu".to_string()),
                false
            )],
        ],
        "settings keyboard mismatch"
    );
    let kb = &settings_kb.inline_keyboard;
    assert_eq!(kb[0][1].style.as_deref(), Some("success"));
    assert_eq!(kb[1][0].style.as_deref(), Some("success"));
    assert_eq!(kb[1][2].style.as_deref(), Some("danger"));
    for (row, col) in [(0, 0), (0, 2), (1, 1), (2, 0), (2, 1), (3, 0)] {
        assert!(
            kb[row][col].style.is_none(),
            "button ({row},{col}) should stay default"
        );
    }
    let serialized = serde_json::to_value(&settings_kb).unwrap();
    let active_lang = &serialized["inline_keyboard"][0][1];
    assert_eq!(active_lang["disabled"], json!({}));
    assert!(active_lang.get("callback_data").is_none());
    assert!(active_lang.get("url").is_none());

    for (offset, data) in ["hub:stats", "hub:series", "hub:exportfav", "hub:favlatest"]
        .iter()
        .enumerate()
    {
        let update_id = 100 + offset as i64;
        dispatch_update(
            state.clone(),
            callback_update(update_id, 1001, 1001, 1, data, None),
        )
        .await;
        let calls = mock.take();
        assert!(
            has_method(&calls, "answerCallbackQuery"),
            "{data}: {calls:?}"
        );
        assert!(
            has_method(&calls, "sendMessage")
                || has_method(&calls, "sendRichMessage")
                || has_method(&calls, "editMessageText")
                || has_method(&calls, "sendDocument"),
            "{data}: {calls:?}"
        );
    }

    dispatch_update(state.clone(), message_update(200, 1001, 1001, 200, "/help")).await;
    let calls = mock.take();
    let help_call = find_rich_send(&calls).expect("help rich reply");
    let help_text = rich_html(help_call);
    assert!(
        help_text.starts_with("<h3>📖 Help</h3>"),
        "help text={help_text}"
    );
    assert!(
        help_text.contains("<details open><summary>"),
        "query help section must default open: {help_text}"
    );
    assert!(
        help_text.contains("<footer>"),
        "help footer missing: {help_text}"
    );
    assert!(
        help_text.contains("four hubs: Search, Discover, Collection and Settings"),
        "help intro missing: {help_text}"
    );
    assert!(
        help_text.contains("3-day favorites report"),
        "help push note missing: {help_text}"
    );
    assert!(!help_text.contains("〔 帮助 〕"), "help text={help_text}");
    for command in [
        "/s",
        "/rank",
        "/rookie",
        "/fav",
        "/unfav",
        "/myfav",
        "/favlatest",
        "/series",
        "/exportfav",
        "/push",
        "/language",
        "/history",
        "/stats",
    ] {
        assert!(
            help_text.contains(command),
            "help missing {command}: {help_text}"
        );
    }
    for retired in ["/search", "/magnet", "/m "] {
        assert!(
            !help_text.contains(retired),
            "help still advertises {retired}: {help_text}"
        );
    }
    assert_keyboard(
        help_call,
        &[
            &[
                ("🔍 Search Actress", "nav:page:search"),
                ("⚙️ Settings", "nav:page:settings"),
            ],
            &[("Main Menu", "nav:page:menu")],
        ],
    );
}

#[tokio::test]
async fn navigation_hubs_search_and_magnet_retirement() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;

    // /start: exactly four destinations in a balanced 2x2 grid.
    dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/start")).await;
    let calls = mock.take();
    let start_call = find_rich_send(&calls).expect("start rich reply");
    assert_eq!(
        state.favorites.peek_user_language(1001).await.as_deref(),
        Some("en_US")
    );
    assert_keyboard(
        start_call,
        &[
            &[
                ("🔍 Search Actress", "nav:page:search"),
                ("🧭 Discover", "hub:discover"),
            ],
            &[
                ("⭐ Collection", "hub:collection"),
                ("⚙️ Settings", "nav:page:settings"),
            ],
        ],
    );
    let menu_msg = state
        .activity
        .get(1001)
        .and_then(|session| session.message_ids.first().copied())
        .expect("active menu session");

    // hub:discover edits the active menu card in place and shows only the two rankings.
    dispatch_update(
        state.clone(),
        callback_update(2, 1001, 1001, menu_msg, "hub:discover", None),
    )
    .await;
    let calls = mock.take();
    assert!(
        calls
            .iter()
            .any(|call| call.method == "answerCallbackQuery"),
        "calls={calls:?}"
    );
    assert!(
        calls
            .iter()
            .all(|call| call.method != "sendMessage" && call.method != "sendRichMessage"),
        "hub:discover should edit in place: {calls:?}"
    );
    let discover = find_rich_edit(&calls).expect("discover rich edit");
    assert_eq!(
        discover.body.get("message_id").and_then(Value::as_i64),
        Some(menu_msg)
    );
    let discover_text = rich_html(discover);
    assert!(
        discover_text.starts_with("<h3>🧭 Discover</h3>"),
        "text={discover_text}"
    );
    assert!(
        !discover_text.contains("〔") && !discover_text.contains("<code>"),
        "no shelf tag: {discover_text}"
    );
    assert!(
        discover_text.contains("<p><i>See who is hot and who just debuted."),
        "text={discover_text}"
    );
    assert_keyboard(
        discover,
        &[
            &[
                ("🏆 Top Actresses", "nav:page:rank:page:1"),
                ("🌱 New Faces", "nav:page:rookie:page:1"),
            ],
            &[("Main Menu", "nav:page:menu")],
        ],
    );

    // hub:collection edits in place (rich); export now lives here rather than in Settings.
    dispatch_update(
        state.clone(),
        callback_update(3, 1001, 1001, menu_msg, "hub:collection", None),
    )
    .await;
    let calls = mock.take();
    assert!(
        calls
            .iter()
            .all(|call| call.method != "sendMessage" && call.method != "sendRichMessage"),
        "hub:collection should edit in place: {calls:?}"
    );
    let collection = find_rich_edit(&calls).expect("collection rich edit");
    assert_eq!(
        collection.body.get("message_id").and_then(Value::as_i64),
        Some(menu_msg)
    );
    let collection_text = rich_html(collection);
    assert!(
        collection_text.starts_with("<h3>⭐ Collection</h3>"),
        "text={collection_text}"
    );
    assert!(!collection_text.contains("〔"), "text={collection_text}");
    assert!(
        collection_text.contains(
            "Your favorite actresses, their new works, series subscriptions and export all live here."
        ),
        "text={collection_text}"
    );
    assert_keyboard(
        collection,
        &[
            &[
                ("⭐ My Favorites", "nav:page:favindex:page:1:sort:date"),
                ("🆕 New Works", "hub:favlatest"),
            ],
            &[
                ("🔍 Search favorites", "hub:favsearch"),
                ("📺 Series", "hub:series"),
            ],
            &[
                ("📤 Export Favorites", "hub:exportfav"),
                ("Main Menu", "nav:page:menu"),
            ],
        ],
    );

    // Search screen: history + main menu only, no standalone magnet button.
    dispatch_update(
        state.clone(),
        callback_update(4, 1001, 1001, menu_msg, "nav:page:search", None),
    )
    .await;
    let calls = mock.take();
    let search = find_rich_edit(&calls).expect("search rich edit");
    let search_text = rich_html(search);
    assert!(
        search_text.starts_with("<h3>🔍 Search Actress</h3>"),
        "text={search_text}"
    );
    assert!(!search_text.contains("〔"), "text={search_text}");
    assert!(
        search_text.contains("<p>🔍 Send an actress name to search"),
        "text={search_text}"
    );
    assert!(
        !search_text.contains("<p><p>") && !search_text.contains("</p></p>"),
        "search prompt must not nest paragraphs: {search_text}"
    );
    assert!(
        search_text.matches("<br>").count() >= 3,
        "search_actress lines should use <br>: {search_text}"
    );
    assert!(
        search_text.contains("Magnets: open an actress's Latest works"),
        "text={search_text}"
    );
    assert!(
        search_text.ends_with("</footer>") && search_text.contains("<footer>Magnets:"),
        "search footer: {search_text}"
    );
    assert_keyboard(
        search,
        &[&[
            ("🕘 History", "nav:page:hist:page:1"),
            ("Main Menu", "nav:page:menu"),
        ]],
    );

    // Old nav:page:magnet callbacks still resolve, now to the retired guidance card.
    dispatch_update(
        state.clone(),
        callback_update(5, 1001, 1001, menu_msg, "nav:page:magnet", None),
    )
    .await;
    let calls = mock.take();
    assert!(
        calls
            .iter()
            .all(|call| call.method != "sendMessage" && call.method != "sendRichMessage"),
        "magnet guidance should edit in place: {calls:?}"
    );
    let guidance = find_rich_edit(&calls).expect("magnet guidance rich edit");
    let guidance_text = rich_html(guidance);
    assert!(
        guidance_text.starts_with("<h3>🧲 Magnets are now on work cards</h3>"),
        "text={guidance_text}"
    );
    assert!(!guidance_text.contains("〔"), "text={guidance_text}");
    assert!(
        guidance_text.contains("Magnet search is no longer a standalone feature."),
        "text={guidance_text}"
    );
    assert!(
        !guidance_text.contains("<p><p>") && !guidance_text.contains("</p></p>"),
        "magnet prompt must not nest paragraphs: {guidance_text}"
    );
    assert_keyboard(
        guidance,
        &[&[
            ("🔍 Search Actress", "nav:page:search"),
            ("Main Menu", "nav:page:menu"),
        ]],
    );
    assert_eq!(
        guidance.body["reply_markup"]["inline_keyboard"][0][0]["style"],
        json!("primary")
    );
    assert!(
        guidance.body["reply_markup"]["inline_keyboard"][0][1]
            .get("style")
            .is_none()
    );

    // /search, /magnet, /m and free-text AV IDs all return the guidance card
    // without touching magnet sources or recording history.
    for (offset, text) in [
        (10, "/search"),
        (11, "/search SSIS-123"),
        (12, "/magnet SSIS-123"),
        (13, "/m SSIS-123"),
        (14, "SSIS-123"),
    ] {
        dispatch_update(
            state.clone(),
            message_update(offset, 1001, 1001, offset, text),
        )
        .await;
        let calls = mock.take();
        let sent = find_rich_send(&calls)
            .unwrap_or_else(|| panic!("{text} produced no rich reply: {calls:?}"));
        let sent_text = rich_html(sent);
        assert!(
            sent_text.contains("Magnets are now on work cards"),
            "{text}: {sent_text}"
        );
        assert!(
            !sent_text.contains("magnet:?") && !sent_text.contains("Searching magnets"),
            "{text} must not run a magnet search: {sent_text}"
        );
        assert_keyboard(
            sent,
            &[&[
                ("🔍 Search Actress", "nav:page:search"),
                ("Main Menu", "nav:page:menu"),
            ]],
        );
        assert_eq!(
            sent.body["reply_markup"]["inline_keyboard"][0][0]["style"],
            json!("primary"),
            "{text}: Search Actress must be primary"
        );
    }
    assert_eq!(
        state.favorites.get_stat("total_magnet_searches").await,
        None
    );
    let history = state.favorites.get_recent_favorite_queries(1001, 50).await;
    assert!(
        history.is_empty(),
        "retired magnet queries must not be recorded: {history:?}"
    );

    // Old signed action prefixes stay recognized: a bad magnet token goes through
    // signed-action resolution ("expired"), not the legacy-button alert.
    dispatch_update(
        state.clone(),
        callback_update(
            20,
            1001,
            1001,
            1,
            "act:magnet:00000000:deadbeefdeadbeef:1",
            None,
        ),
    )
    .await;
    let calls = mock.take();
    let answer = calls
        .iter()
        .find(|call| call.method == "answerCallbackQuery")
        .expect("answer");
    assert_eq!(
        answer.body.get("text").and_then(Value::as_str),
        Some("⚠️ Link expired, please search again")
    );
    assert_eq!(
        answer.body.get("show_alert").and_then(Value::as_bool),
        Some(false)
    );
}

#[tokio::test]
async fn history_hides_legacy_av_id_queries_and_uses_search_actions() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;
    assert!(state.favorites.sync_user(1001, None, None, None).await);
    assert!(state.favorites.sync_user(1002, None, None, None).await);
    // Simulate rows recorded before standalone magnet search was retired.
    assert!(
        state
            .favorites
            .record_favorite_query(1001, "SSIS-123")
            .await
    );
    assert!(
        state
            .favorites
            .record_favorite_query(1001, "三上悠亚")
            .await
    );
    assert!(
        state
            .favorites
            .record_favorite_query(1001, "Yua Mikami")
            .await
    );

    dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/history")).await;
    let calls = mock.take();
    let sent = find_rich_send(&calls).expect("history rich reply");
    let text = rich_html(sent);
    assert!(
        text.starts_with("<h3>🕘 Recent Searches</h3>"),
        "text={text}"
    );
    assert!(!text.contains("〔"), "text={text}");
    assert!(
        text.contains("<b>01</b>"),
        "numbered items expected: {text}"
    );
    assert!(text.contains("<footer>"), "footer expected: {text}");
    assert!(text.contains("Yua Mikami"), "text={text}");
    assert!(text.contains("三上悠亚"), "text={text}");
    assert!(
        !text.contains("SSIS-123"),
        "legacy AV-ID row must be hidden: {text}"
    );
    assert!(text.contains("2 entries"), "text={text}");
    assert!(
        !text.to_lowercase().contains("magnet"),
        "history must not mention magnets: {text}"
    );
    let history_buttons: Vec<(String, String)> = button_rows(sent)
        .into_iter()
        .flatten()
        .filter(|(_, data)| data != "nav:page:menu")
        .collect();
    assert_eq!(history_buttons.len(), 2, "buttons={history_buttons:?}");
    for (label, data) in &history_buttons {
        assert!(
            data.starts_with("act:search:"),
            "history button {label} should replay an actress search: {data}"
        );
    }

    // A user whose only history is AV-ID rows sees the empty state.
    assert!(
        state
            .favorites
            .record_favorite_query(1002, "SSIS-123")
            .await
    );
    dispatch_update(state.clone(), message_update(2, 1002, 1002, 2, "/history")).await;
    let calls = mock.take();
    let sent = find_rich_send(&calls).expect("empty history rich reply");
    let text = rich_html(sent);
    assert!(text.contains("No search history yet."), "text={text}");
    assert!(text.contains("<h3>"), "text={text}");
    assert!(!text.contains("SSIS-123"), "text={text}");
    assert!(!text.contains("〔"), "text={text}");
}

#[tokio::test]
async fn rich_callback_session_restores_from_rich_message_and_edits_in_place() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;

    // Settings card stored as a rich message (rich_message echoed by mock).
    dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/language")).await;
    let calls = mock.take();
    let sent = find_rich_send(&calls).expect("rich settings reply");
    let sent_html = rich_html(sent);
    assert!(sent_html.starts_with("<h3>⚙️ Settings</h3>"), "{sent_html}");
    let session = state.activity.get(1001).expect("session after /language");
    assert!(
        matches!(
            state.activity.get(1001).unwrap().form,
            javbot_core::activity::SessionForm::Rich
        ),
        "settings reply must establish a Rich session"
    );
    let msg_id = session.message_ids[0];

    // Simulate Telegram echoing the rich message back for a later callback: the
    // session was evicted, so ActivityManager must restore it from `rich_message`
    // and edit the rich card in place via `editMessageText(rich_message=…)`.
    state.activity.clear(1001);
    {
        let q_data = "lang:en_US".to_string();
        let rich_msg = Message {
            message_id: msg_id,
            chat: Chat {
                id: 1001,
                chat_type: "private".to_string(),
                ..Default::default()
            },
            rich_message: Some(json!({"html": sent_html})),
            reply_markup: Some(InlineKeyboardMarkup::new(vec![vec![
                InlineKeyboardButton::callback("English", q_data.clone()),
                InlineKeyboardButton::callback("日本語", "lang:ja_JP"),
            ]])),
            ..Default::default()
        };
        let restored = state
            .activity
            .show_rich(
                &state.telegram,
                &q_data,
                &rich_msg,
                1001,
                &sent_html,
                None,
                true,
            )
            .await;
        assert!(restored.is_ok(), "rich restore path should succeed");
        let calls = mock.take();
        assert!(
            calls
                .iter()
                .any(|c| c.method == "editMessageText" && c.body.get("rich_message").is_some()),
            "restored rich session must edit in place through rich_message: {calls:?}"
        );
        let restored_session = state.activity.get(1001);
        assert_eq!(
            restored_session.as_ref().map(|s| s.form),
            Some(javbot_core::activity::SessionForm::Rich),
            "rich_message must restore a Rich session: {restored_session:?}"
        );
        assert_eq!(
            restored_session.as_ref().map(|s| s.message_ids.clone()),
            Some(vec![msg_id])
        );
        // Clear again so the next callback starts from the restored-state path.
        state.activity.clear(1001);
    }

    let mut cb = callback_update(2, 1001, 1001, msg_id, "lang:ja_JP", None);
    if let Some(q) = cb.callback_query.as_mut() {
        q.message.as_mut().unwrap().rich_message = Some(json!({"html": sent_html}));
        q.message.as_mut().unwrap().reply_markup = Some(InlineKeyboardMarkup::new(vec![vec![
            InlineKeyboardButton::callback("English", "lang:en_US"),
            InlineKeyboardButton::callback("日本語", "lang:ja_JP"),
        ]]));
    }
    dispatch_update(state.clone(), cb).await;
    let calls = mock.take();
    assert!(
        calls.iter().any(|c| c.method == "answerCallbackQuery"),
        "calls={calls:?}"
    );
    assert_eq!(
        state.favorites.peek_user_language(1001).await.as_deref(),
        Some("ja_JP")
    );
    let edited = find_rich_edit(&calls).expect("rich edit from restored rich message");
    assert_eq!(
        edited.body.get("message_id").and_then(Value::as_i64),
        Some(msg_id)
    );
    assert!(edited.body.get("text").is_none());
    let html = rich_html(edited);
    assert!(html.starts_with("<h3>⚙️ 設定</h3>"), "{html}");
    // Active language is now Japanese: disabled + success, no callback_data.
    let kb = &edited.body["reply_markup"]["inline_keyboard"];
    assert_eq!(kb[0][2]["text"], json!("日本語"));
    assert_eq!(kb[0][2]["disabled"], json!({}));
    assert_eq!(kb[0][2]["style"], json!("success"));
    assert!(kb[0][2].get("callback_data").is_none());
    assert_eq!(kb[0][1]["callback_data"], json!("lang:en_US"));
}

#[tokio::test]
async fn rich_edit_without_session_falls_back_to_new_rich_message() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;

    // A callback whose message is not attached to any session (message_id has no
    // rich_message, no photo, no text) → editHtmlOrSend still tries a rich edit.
    dispatch_update(
        state.clone(),
        callback_update(1, 1001, 1001, 4242, "lang:en_US", None),
    )
    .await;
    let calls = mock.take();
    let edited = find_rich_edit(&calls).expect("rich edit attempt");
    assert_eq!(
        edited.body.get("message_id").and_then(Value::as_i64),
        Some(4242)
    );
    assert_eq!(
        state.favorites.peek_user_language(1001).await.as_deref(),
        Some("en_US")
    );
}

#[tokio::test]
async fn rich_cards_cover_stats_push_and_search_prompt_commands() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;

    // /stats (empty): title + stats_empty paragraph, main menu default button.
    dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/stats")).await;
    let calls = mock.take();
    let sent = find_rich_send(&calls).expect("stats rich reply");
    let html = rich_html(sent);
    assert!(html.starts_with("<h3>📊 Usage Statistics</h3>"), "{html}");
    assert!(html.contains("No statistics yet"), "{html}");
    assert!(!html.contains("〔"), "{html}");
    assert!(
        sent.body["reply_markup"]["inline_keyboard"][0][0]
            .get("style")
            .is_none()
    );

    // /stats with data → table.
    state.favorites.increment_stat("total_searches", 4).await;
    dispatch_update(state.clone(), message_update(2, 1001, 1001, 2, "/stats")).await;
    let calls = mock.take();
    let sent = find_rich_send(&calls).expect("stats rich reply with data");
    let html = rich_html(sent);
    assert!(html.contains("<table bordered striped>"), "{html}");
    assert!(html.contains("<td>4</td>"), "{html}");
    assert!(!html.contains("<code>"), "{html}");

    // /s (no args): search prompt title + paragraph + footer.
    dispatch_update(state.clone(), message_update(3, 1001, 1001, 3, "/s")).await;
    let calls = mock.take();
    let sent = find_rich_send(&calls).expect("search prompt rich reply");
    let html = rich_html(sent);
    assert!(html.starts_with("<h3>🔍 Search Actress</h3>"), "{html}");
    assert!(html.contains("<footer>"), "{html}");
    assert!(!html.contains("〔"), "{html}");

    // /language with an unsupported code: title + paragraph, default after-action keyboard.
    dispatch_update(
        state.clone(),
        message_update(4, 1001, 1001, 4, "/language klingon"),
    )
    .await;
    let calls = mock.take();
    let sent = find_rich_send(&calls).expect("lang invalid rich reply");
    let html = rich_html(sent);
    assert!(html.starts_with("<h3>⚙️ Settings</h3>"), "{html}");
    assert!(html.contains("Unsupported language code"), "{html}");
    let kb = &sent.body["reply_markup"]["inline_keyboard"];
    assert_eq!(kb[0][0]["callback_data"], json!("nav:page:settings"));
    assert!(kb[0][0].get("style").is_none());
    assert!(kb[0][1].get("style").is_none());

    // /push (unknown argument): usage card.
    dispatch_update(
        state.clone(),
        message_update(5, 1001, 1001, 5, "/push maybe"),
    )
    .await;
    let calls = mock.take();
    let sent = find_rich_send(&calls).expect("push usage rich reply");
    let html = rich_html(sent);
    assert!(html.starts_with("<h3>📬 PUSH</h3>"), "{html}");
    assert!(
        html.contains("Usage: <code>/push [on|digest|off]</code>"),
        "{html}"
    );
    assert!(!html.contains("〔"), "{html}");

    // /admin: plain HTML health card with title and emoji section headings.
    dispatch_update(state.clone(), message_update(6, 1001, 1001, 6, "/admin")).await;
    let calls = mock.take();
    let sent = find_plain_send(&calls).expect("admin plain HTML reply");
    assert!(
        !calls.iter().any(|call| call.method == "sendRichMessage"),
        "{calls:?}"
    );
    let html = html_text(sent);
    assert!(html.starts_with("<b>🩺 健康状态</b>"), "{html}");
    assert!(html.contains("<b>📦 缓存</b>"), "{html}");
    assert!(html.contains("<b>⚡ 响应速度</b>"), "{html}");
    assert!(html.contains("<b>🗄️ SQLite</b>"), "{html}");
    assert!(html.contains("<b>🌐 数据源</b>"), "{html}");
    assert!(html.contains("<b>🔐 回调存储</b>"), "{html}");
    assert!(html.contains("<b>⚠️ 最近错误</b>"), "{html}");
    assert!(
        !html.contains("<h3>") && !html.contains("<h4>") && !html.contains("<p>"),
        "{html}"
    );
    assert!(!html.contains("〔"), "{html}");
}

#[tokio::test]
async fn settings_disabled_buttons_carry_no_callback_payload() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;
    state.favorites.set_user_language(1001, "ja_JP").await;
    dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/language")).await;
    let calls = mock.take();
    let sent = find_rich_send(&calls).expect("settings rich reply");
    let kb = &sent.body["reply_markup"]["inline_keyboard"];
    // Active language button: disabled marker, success style, no callback_data/url.
    let active = &kb[0][2];
    assert_eq!(active["text"], json!("日本語"));
    assert_eq!(active["disabled"], json!({}));
    assert_eq!(active["style"], json!("success"));
    assert!(active.get("callback_data").is_none());
    assert!(active.get("url").is_none());
    // Active push mode (default instant): disabled marker, success style.
    let active_mode = &kb[1][0];
    assert!(active_mode.get("disabled").is_some());
    assert!(active_mode.get("callback_data").is_none());
    assert_eq!(active_mode["style"], json!("success"));
    // Unselected off mode: danger style.
    assert_eq!(kb[1][2]["callback_data"], json!("pushmode:off"));
    assert_eq!(kb[1][2]["style"], json!("danger"));
    // No button text keeps the old checkmark prefix.
    for row in kb.as_array().unwrap() {
        for button in row.as_array().unwrap() {
            let label = button["text"].as_str().unwrap();
            assert!(!label.contains('✓'), "checkmark prefix leaked: {label}");
        }
    }
}

#[tokio::test]
async fn rank_cards_render_rich_blocks_and_status_fallbacks() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let mut config = test_config(&dir);
    // Dead local proxy: every upstream fetch fails immediately, so the rank
    // handler falls back to its cache / status card without live network I/O.
    config.proxy_addr = "http://127.0.0.1:1".to_string();
    let state = test_state_with_config(&mock, &dir, config).await;
    state.favorites.set_user_language(1001, "zh_CN").await;

    // Rookie list: an empty cached rookie list renders the rich error status card.
    state
        .service
        .rank_cache()
        .set(&("rookie",), json!([]), None, false);
    dispatch_update(state.clone(), message_update(1, 1001, 1001, 1, "/rookie")).await;
    let calls = mock.take();
    assert!(
        calls
            .iter()
            .any(|c| c.method == "sendChatAction" && c.body["action"] == json!("typing")),
        "typing action before rank fetch: {calls:?}"
    );
    assert!(
        !calls.iter().any(|c| c.method == "sendRichMessage"),
        "rookie status should be plain HTML: {calls:?}"
    );
    let sent = find_plain_send(&calls).expect("rookie plain HTML status card");
    let html = html_text(sent);
    assert!(html.starts_with("<b>🌱 近期出道女优</b>"), "{html}");
    assert!(
        html.contains("⚠️ 暂时无法获取新人名单，请稍后重试。"),
        "{html}"
    );
    assert!(
        html.ends_with("⚠️ 暂时无法获取新人名单，请稍后重试。"),
        "{html}"
    );
    assert!(
        html.contains("<i>📄 来源：AV女優データ帳 · 第 1 页</i>"),
        "{html}"
    );
    assert!(
        !html.contains("〔")
            && !html.contains("<code>")
            && !html.contains("<h3>")
            && !html.contains("<footer>"),
        "{html}"
    );
    let kb = &sent.body["reply_markup"]["inline_keyboard"];
    assert_eq!(kb[0][0]["text"], json!("🔄 重试"));
    assert_eq!(
        kb[0][0]["callback_data"],
        json!("nav:page:rookie:page:1:limit:20")
    );
    assert_eq!(kb[1][0]["text"], json!("🏆 热门榜"));
    assert_eq!(kb[1][1]["text"], json!("主菜单"));

    // Hot ranking: cached source page renders the plain HTML card. The cached
    // note is only added when the handler falls back to a cached page after a
    // fetch miss (UI: `insert_note_after_title`, covered by the rank.rs unit
    // tests); `get_hot_star_rankings` shares the same cache, so a warm page is
    // returned directly without the note.
    let cached_stars = vec![
        ActorSearchResult {
            name: "Actress <A>".to_string(),
            ..Default::default()
        },
        ActorSearchResult {
            name: "Actress B".to_string(),
            ..Default::default()
        },
    ];
    state
        .service
        .rank_cache()
        .set(&("rank", 20i64, 1i64), json!(cached_stars), None, false);
    dispatch_update(state.clone(), message_update(2, 1001, 1001, 2, "/rank")).await;
    let calls = mock.take();
    assert!(
        !calls.iter().any(|c| c.method == "sendRichMessage"),
        "rank card should be plain HTML: {calls:?}"
    );
    let sent = find_plain_send(&calls).expect("rank plain HTML card");
    let html = html_text(sent);
    assert!(html.starts_with("<b>🏆 热门女优排行榜</b>"), "{html}");
    assert!(
        html.contains("<i>📄 来源：JavDb 排行榜 · 第 1 页</i>"),
        "{html}"
    );
    assert!(
        html.contains("<b>01</b>  <code>Actress &lt;A&gt;</code>"),
        "{html}"
    );
    assert!(html.contains("<b>02</b>  <code>Actress B</code>"), "{html}");
    assert!(
        html.ends_with("<i>💡 回复序号可查看资料（群聊请回复榜单消息）</i>\n\n<i>📄 来源：JavDb 排行榜 · 第 1 页</i>"),
        "{html}"
    );
    assert!(
        !html.contains("💾"),
        "warm cache serves the page directly: {html}"
    );
    assert!(
        !html.contains("〔")
            && !html.contains("<h3>")
            && !html.contains("<footer>")
            && !html.contains("<p>"),
        "{html}"
    );

    // Pagination callback edits the active plain HTML card in place.
    let token = state.callback.act_callback_data("magnet", "SSIS-123");
    let _ = token;
    let rank_msg = state
        .activity
        .get(1001)
        .and_then(|session| session.message_ids.first().copied())
        .expect("rank session");
    dispatch_update(
        state.clone(),
        callback_update(
            3,
            1001,
            1001,
            rank_msg,
            "nav:page:rank:page:1:limit:10",
            None,
        ),
    )
    .await;
    let calls = mock.take();
    assert!(
        calls
            .iter()
            .any(|c| c.method == "sendChatAction" && c.body["action"] == json!("typing")),
        "typing action before callback rank fetch: {calls:?}"
    );
    assert!(
        !calls.iter().any(|c| c.method == "sendRichMessage"
            || (c.method == "editMessageText" && c.body.get("rich_message").is_some())),
        "rank callback should edit plain HTML: {calls:?}"
    );
    let edited = find_plain_edit(&calls).expect("rank plain HTML edit");
    let html = html_text(edited);
    assert!(html.starts_with("<b>🏆 热门女优排行榜</b>"), "{html}");
    assert!(
        !html.contains("<h3>") && !html.contains("<footer>"),
        "{html}"
    );
}

#[tokio::test]
async fn magnet_cards_render_rich_blocks_with_notes() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;
    state.favorites.set_user_language(1001, "zh_CN").await;

    // Cached magnet lookup returns without touching any network source.
    let links = vec![serde_json::json!({
        "title": "SSIS-123 Title",
        "magnet": "magnet:?xt=urn:btih:ABC",
        "size": "1.2GB",
        "source": "javbus",
        "tags": ["中字"],
        "seeders": 12
    })];
    state
        .service
        .magnet_cache()
        .set(&("SSIS-123", 5usize, false), json!(links), None, false);
    let payload = "SSIS-123";
    let token = state.callback.act_callback_data("magnet", payload);
    let msg = Message {
        message_id: 900,
        chat: Chat {
            id: 1001,
            chat_type: "private".to_string(),
            ..Default::default()
        },
        text: Some("work card".to_string()),
        ..Default::default()
    };
    dispatch_update(
        state.clone(),
        Update {
            update_id: 1,
            callback_query: Some(CallbackQuery {
                id: "cb-1".to_string(),
                from: user(1001),
                message: Some(msg),
                data: Some(token),
            }),
            ..Default::default()
        },
    )
    .await;
    let calls = mock.take();
    assert!(
        calls
            .iter()
            .any(|c| c.method == "sendChatAction" && c.body["action"] == json!("typing")),
        "typing action before magnet lookup: {calls:?}"
    );
    assert!(
        !calls.iter().any(|c| c.method == "sendRichMessage"),
        "magnet reply should be plain HTML: {calls:?}"
    );
    let sent = find_plain_send(&calls).expect("magnet plain HTML reply");
    let html = html_text(sent);
    assert!(html.starts_with("<b>🧲 磁力搜索</b>"), "{html}");
    assert!(html.contains("🔍 <b>SSIS-123</b>"), "{html}");
    assert!(
        html.contains("<b>🧲 磁力搜索</b>\n<i>💾 以下为最近一次缓存结果</i>\n\n🔍 <b>SSIS-123</b>"),
        "{html}"
    );
    assert!(
        html.contains("🎯 <b>01</b>  <b>SSIS-123 Title</b>"),
        "{html}"
    );
    assert!(
        html.contains("📦 1.2GB · 💬 中字 · 🌱 做种 12\n<code>magnet:?xt=urn:btih:ABC</code>"),
        "{html}"
    );
    assert!(html.ends_with("<i>📡 数据来源：javbus</i>"), "{html}");
    assert!(
        !html.contains("〔")
            && !html.contains("<h3>")
            && !html.contains("<footer>")
            && !html.contains("<p>"),
        "{html}"
    );
}

// ===== favorites index + local favorites search (2026-12-27) =====

/// Seed the L2 profile cache (schema 4 wrapper) for `name` so opening a
/// favorite card resolves locally instead of scraping JavBus/Wiki/JavDb
/// (its upstream clients are rate-limited to ~2s per call, which would make
/// this e2e take tens of seconds; the card still renders as a text card
/// because the synthetic profile has no avatar).
async fn seed_local_profile(state: &Arc<AppState>, name: &str, star_name: &str) {
    let config = &state.config;
    let profile = json!({
        "_cache_schema": 4,
        "found": true,
        "query": name,
        "star_name": star_name,
        "star_id": "SSIS-123",
    });
    assert!(
        state
            .search_cache
            .set_profile(
                &normalize_name(name),
                star_name,
                config.latest_limit,
                config.top_limit,
                config.uncensored,
                &profile,
                3600,
            )
            .await,
        "seed profile cache for {name}"
    );
}

async fn add_favorites(user_id: i64, state: &Arc<AppState>, count: usize) {
    assert!(state.favorites.sync_user(user_id, None, None, None).await);
    for idx in 0..count {
        assert!(
            state
                .favorites
                .add_favorite(user_id, &format!("Actress {idx:03}"), None, None)
                .await
        );
    }
}

async fn add_random_favorite(
    user_id: i64,
    state: &Arc<AppState>,
    name: &str,
    aliases: &[&str],
    nickname: &str,
) {
    let data = json!({
        "extra_info": {
            "aliases": aliases,
            "nickname": nickname,
        }
    });
    assert!(
        state
            .favorites
            .add_favorite(user_id, name, None, Some(&data))
            .await
    );
}

/// Any favorite card message: plain HTML text send/edit or a photo caption.
fn card_text_of(call: &MockCall) -> Option<String> {
    if call.method == "sendPhoto" {
        return call
            .body
            .get("caption")
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    let text = call.body.get("text").and_then(Value::as_str)?;
    if call.body.get("rich_message").is_some() {
        return None;
    }
    if call.method == "sendMessage" || call.method == "editMessageText" {
        return Some(text.to_string());
    }
    None
}

fn find_card(calls: &[MockCall]) -> Option<(&MockCall, String)> {
    calls
        .iter()
        .find_map(|call| card_text_of(call).map(|text| (call, text)))
}

#[tokio::test]
async fn favorites_index_is_plain_html_with_global_number_buttons() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;
    state.favorites.set_user_language(2401, "zh_CN").await;
    add_favorites(2401, &state, 12).await;

    // /myfav -> plain HTML catalogue page 1 (no rich blocks, copyable <code>).
    dispatch_update(state.clone(), message_update(1, 2401, 2401, 1, "/myfav")).await;
    let calls = mock.take();
    assert!(
        !has_method(&calls, "sendRichMessage"),
        "index must be plain HTML: {calls:?}"
    );
    let sent = find_plain_send(&calls).expect("plain HTML index send");
    assert_eq!(sent.body.get("parse_mode"), Some(&json!("HTML")));
    let html = html_text(sent);
    assert!(html.starts_with("<b>⭐ 我的收藏</b>"), "{html}");
    assert!(html.contains("<i>📊 共 12 位 · 📄 第 1/2 页</i>"), "{html}");
    assert!(
        html.contains("<b>01</b>  <code>Actress 011</code>"),
        "{html}"
    );
    assert!(
        html.contains("<b>10</b>  <code>Actress 002</code>"),
        "{html}"
    );
    assert!(html.contains("<i>💡 点按下方数字打开收藏卡</i>"), "{html}");
    assert!(
        !html.contains("<h3>") && !html.contains("<p>") && !html.contains("<footer>"),
        "{html}"
    );
    let rows = button_rows(sent);
    assert_eq!(
        rows.len(),
        5,
        "2 number rows + pager + actions + bottom: {rows:?}"
    );
    assert_eq!(
        rows[0],
        vec![
            (
                "01".to_string(),
                "nav:page:favlist:page:1:sort:date".to_string()
            ),
            (
                "02".to_string(),
                "nav:page:favlist:page:2:sort:date".to_string()
            ),
            (
                "03".to_string(),
                "nav:page:favlist:page:3:sort:date".to_string()
            ),
            (
                "04".to_string(),
                "nav:page:favlist:page:4:sort:date".to_string()
            ),
            (
                "05".to_string(),
                "nav:page:favlist:page:5:sort:date".to_string()
            ),
        ]
    );
    assert_eq!(
        rows[1][4],
        (
            "10".to_string(),
            "nav:page:favlist:page:10:sort:date".to_string()
        )
    );
    assert_eq!(
        rows[2],
        vec![(
            "下一页 ➡️".to_string(),
            "nav:page:favindex:page:2:sort:date".to_string()
        )]
    );
    assert_eq!(
        rows[3][0],
        ("🔍 搜索收藏".to_string(), "hub:favsearch".to_string())
    );
    assert_eq!(
        rows[3][1],
        (
            "排序 · 收藏时间".to_string(),
            "nav:page:favindex:page:1:sort:name".to_string()
        )
    );
    assert_eq!(
        rows[4],
        vec![
            ("← 收藏".to_string(), "hub:collection".to_string()),
            ("主菜单".to_string(), "nav:page:menu".to_string()),
        ]
    );
    let primary_count = sent.body["reply_markup"]["inline_keyboard"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|row| row.as_array().unwrap().iter())
        .filter(|button| button.get("style") == Some(&json!("primary")))
        .count();
    assert_eq!(primary_count, 1, "exactly one primary on the index");
    let index_msg = state
        .activity
        .get(2401)
        .and_then(|s| s.message_ids.first().copied())
        .expect("index session");
    assert_eq!(
        state.activity.get(2401).unwrap().form,
        javbot_core::activity::SessionForm::Text
    );

    // Page 2 keeps global numbering 11..12 and edits in place with HTML text.
    dispatch_update(
        state.clone(),
        callback_update(
            2,
            2401,
            2401,
            index_msg,
            "nav:page:favindex:page:2:sort:date",
            None,
        ),
    )
    .await;
    let calls = mock.take();
    assert!(
        !has_method(&calls, "sendRichMessage"),
        "favindex stays plain HTML: {calls:?}"
    );
    let edit = find_plain_edit(&calls).expect("favindex edits in place as plain text");
    let html = html_text(edit);
    assert!(html.contains("<i>📊 共 12 位 · 📄 第 2/2 页</i>"), "{html}");
    assert!(
        html.contains("<b>11</b>  <code>Actress 001</code>"),
        "{html}"
    );
    assert!(
        html.contains("<b>12</b>  <code>Actress 000</code>"),
        "{html}"
    );
    let rows = button_rows(edit);
    assert_eq!(rows[0].len(), 2);
    assert_eq!(
        rows[0][0],
        (
            "11".to_string(),
            "nav:page:favlist:page:11:sort:date".to_string()
        )
    );
    assert_eq!(
        rows[0][1],
        (
            "12".to_string(),
            "nav:page:favlist:page:12:sort:date".to_string()
        )
    );
    assert_eq!(
        rows[1],
        vec![(
            "⬅️ 上一页".to_string(),
            "nav:page:favindex:page:1:sort:date".to_string()
        )]
    );

    // Sort button cycles the sort (date -> name) and resets to page 1.
    dispatch_update(
        state.clone(),
        callback_update(
            3,
            2401,
            2401,
            index_msg,
            "nav:page:favindex:page:1:sort:name",
            None,
        ),
    )
    .await;
    let calls = mock.take();
    let edit = find_plain_edit(&calls).expect("sorted index edit");
    let html = html_text(edit);
    // name sort: Actress 000..009 -> the first (#01) is Actress 000.
    assert!(
        html.contains("<b>01</b>  <code>Actress 000</code>"),
        "{html}"
    );
    assert_eq!(
        button_rows(edit)[3][1],
        (
            "排序 · 名称".to_string(),
            "nav:page:favindex:page:1:sort:recent".to_string()
        )
    );

    // Old favlist callback still opens the favorite card carousel with unfavorite.
    // Position 1 (newest date) is Actress 011: resolve it from the local profile
    // cache so the card renders offline without rate-limited upstream lookups.
    seed_local_profile(&state, "Actress 011", "Actress 011").await;
    dispatch_update(
        state.clone(),
        callback_update(
            4,
            2401,
            2401,
            index_msg,
            "nav:page:favlist:page:1:sort:date",
            None,
        ),
    )
    .await;
    let calls = mock.take();
    let card = find_plain_send(&calls)
        .or_else(|| find_plain_edit(&calls))
        .expect("old favlist card renders as plain HTML");
    let card_text = html_text(card);
    assert!(card_text.contains("<b>👩 Actress 011</b>"), "{card_text}");
    let card_rows = button_rows(card);
    let last = card_rows.last().unwrap();
    assert_eq!(last.len(), 1);
    assert!(
        last[0].1.starts_with("act:unfavnow:"),
        "unfavorite button stays: {last:?}"
    );
}

#[tokio::test]
async fn favorites_index_and_search_cover_more_than_200_favorites() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;
    state.favorites.set_user_language(2101, "zh_CN").await;
    add_favorites(2101, &state, 215).await;
    // Favorite #216 (oldest in date order -> last global position 216) with alias/nickname.
    add_random_favorite(2101, &state, "Mikami Yua", &["Yua Chan"], "Mikamin").await;
    // The two favorites whose cards this test opens resolve from the local
    // profile cache (no upstream lookups, no multi-second rate-limit waits).
    seed_local_profile(&state, "Actress 000", "Actress 000").await;
    seed_local_profile(&state, "Actress 015", "Actress 015").await;

    // /myfav: 216 entries -> 22 pages, page 1 lists 10.
    dispatch_update(state.clone(), message_update(1, 2101, 2101, 1, "/myfav")).await;
    let calls = mock.take();
    let sent = find_plain_send(&calls).expect("index send");
    let html = html_text(sent);
    assert!(
        html.contains("<b>01</b>  <code>Mikami Yua</code>"),
        "{html}"
    );
    assert!(
        html.contains("<i>📊 共 216 位 · 📄 第 1/22 页</i>"),
        "{html}"
    );
    let index_msg = state.activity.get(2101).unwrap().message_ids[0];

    // Page 22 shows entries 211..216.
    dispatch_update(
        state.clone(),
        callback_update(
            2,
            2101,
            2101,
            index_msg,
            "nav:page:favindex:page:22:sort:date",
            None,
        ),
    )
    .await;
    let calls = mock.take();
    let edit = find_plain_edit(&calls).expect("page 22 edit");
    let html = html_text(edit);
    assert!(
        html.contains("<i>📊 共 216 位 · 📄 第 22/22 页</i>"),
        "{html}"
    );
    assert!(
        html.contains("<b>211</b>  <code>Actress 005</code>"),
        "{html}"
    );
    assert!(
        html.contains("<b>211</b>  <code>Actress 005</code>"),
        "{html}"
    );
    assert!(
        html.contains("<b>216</b>  <code>Actress 000</code>"),
        "{html}"
    );
    let rows = button_rows(edit);
    assert_eq!(rows[0].len(), 5);
    assert_eq!(rows[0][0].0, "211");
    assert_eq!(rows[0][0].1, "nav:page:favlist:page:211:sort:date");
    assert_eq!(rows[0][4].0, "215");
    assert_eq!(rows[0][4].1, "nav:page:favlist:page:215:sort:date");
    assert_eq!(rows[1].len(), 1);
    assert_eq!(
        rows[1][0],
        (
            "216".to_string(),
            "nav:page:favlist:page:216:sort:date".to_string()
        )
    );

    // Out-of-range page clamps to the last page.
    dispatch_update(
        state.clone(),
        callback_update(
            3,
            2101,
            2101,
            index_msg,
            "nav:page:favindex:page:999:sort:date",
            None,
        ),
    )
    .await;
    let calls = mock.take();
    let html = html_text(find_plain_edit(&calls).expect("clamped edit"));
    assert!(html.contains("第 22/22 页"), "{html}");

    // Local search reaches entries beyond position 200 (alias + nickname + name).
    dispatch_update(
        state.clone(),
        callback_update(4, 2101, 2101, index_msg, "hub:favsearch", None),
    )
    .await;
    let calls = mock.take();
    let prompt = find_rich_send(&calls).expect("search prompt is rich");
    let prompt_html = rich_html(prompt);
    assert!(
        prompt_html.starts_with("<h3>🔍 搜索收藏</h3>"),
        "{prompt_html}"
    );
    assert!(prompt_html.contains("216 位收藏"), "{prompt_html}");
    assert_eq!(
        button_rows(prompt),
        vec![vec![(
            "取消".to_string(),
            "hub:favsearchcancel".to_string()
        )]]
    );

    dispatch_update(state.clone(), message_update(5, 2101, 2101, 5, "MikaMIN")).await;
    let calls = mock.take();
    assert!(
        !has_method(&calls, "sendRichMessage"),
        "result is plain HTML: {calls:?}"
    );
    let sent = find_plain_send(&calls).unwrap_or_else(|| panic!("search result send: {calls:?}"));
    let html = html_text(sent);
    assert!(html.contains("<b>🔍 搜索收藏</b>"), "{html}");
    assert!(html.contains("关键词：<code>MikaMIN</code>"), "{html}");
    assert!(
        html.contains("<b>01</b>  <code>Mikami Yua</code>"),
        "{html}"
    );
    assert!(
        !html.contains("<h3>") && !html.contains("<p>") && !html.contains("<footer>"),
        "{html}"
    );
    let rows = button_rows(sent);
    // Local numbering starts at 01; its callback points at the entry's GLOBAL
    // favlist position (all 216 favorites are searched, most recent date order).
    assert_eq!(rows[0][0].0, "01");
    assert!(
        rows[0][0].1.starts_with("nav:page:favlist:page:"),
        "{rows:?}"
    );
    let global_pos: i64 = rows[0][0]
        .1
        .split(':')
        .find_map(|part| part.parse::<i64>().ok())
        .expect("favlist page number in callback");
    assert!((1..=216).contains(&global_pos), "{rows:?}");

    // Opening the matched card works: every page beyond the old 200-row cap,
    // including page=216 (Mikami Yua) and page=201 (Actress 015), renders the
    // matching favorite in the 216-entry list.
    for (page, expected_name) in [(216, "Actress 000"), (201, "Actress 015")] {
        dispatch_update(
            state.clone(),
            callback_update(
                6 + page,
                2101,
                2101,
                sent_msg_id(&state, 2101),
                &format!("nav:page:favlist:page:{page}:sort:date"),
                None,
            ),
        )
        .await;
        let calls = mock.take();
        let (card_call, card_text) =
            find_card(&calls).unwrap_or_else(|| panic!("card {page} renders: {calls:?}"));
        assert!(
            card_text.starts_with(&format!("<b>👩 {expected_name}</b>")),
            "{card_text}"
        );
        assert!(card_text.contains(&format!("{page} / 216")), "{card_text}");
        // The card's index shortcut points to page ((page-1)/10)+1.
        let index_page = (page - 1) / 10 + 1;
        let card_rows = button_rows(card_call);
        let index_btn = card_rows
            .iter()
            .flatten()
            .find(|(_, data)| data.starts_with("nav:page:favindex:"))
            .cloned()
            .expect("index shortcut on card");
        assert_eq!(
            index_btn.1,
            format!("nav:page:favindex:page:{index_page}:sort:date")
        );
    }

    // No query history or search stats were touched by the local search.
    assert!(
        state
            .favorites
            .get_recent_favorite_queries(2101, 50)
            .await
            .is_empty()
    );
    assert_eq!(state.favorites.get_stat("total_searches").await, None);
}

fn sent_msg_id(state: &Arc<AppState>, user_id: i64) -> i64 {
    state
        .activity
        .get(user_id)
        .and_then(|s| s.message_ids.first().copied())
        .expect("active session")
}

#[tokio::test]
async fn favorites_search_prompt_results_empty_and_cancel_flow() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;
    state.favorites.set_user_language(2201, "zh_CN").await;
    add_favorites(2201, &state, 4).await;
    add_random_favorite(2201, &state, "河北彩花", &["Saika Kawakita"], "Kawa-chan").await;

    // Empty favorites: hub:favsearch goes straight to the empty view (no prompt/pending).
    dispatch_update(
        state.clone(),
        callback_update(1, 2202, 2201, 50, "hub:favsearch", None),
    )
    .await;
    let calls = mock.take();
    assert!(
        find_plain_send(&calls)
            .or_else(|| find_plain_edit(&calls))
            .is_some()
    );
    assert!(!has_method(&calls, "sendRichMessage"));
    assert!(!javbot_core::handlers::favorites::has_pending_fav_search(
        2202
    ));

    // hub:favsearch on the menu message -> Rich prompt with total + cancel.
    dispatch_update(state.clone(), message_update(2, 2201, 2201, 2, "/myfav")).await;
    let calls = mock.take();
    let menu_msg = sent_msg_id(&state, 2201);
    assert!(find_plain_send(&calls).is_some());
    dispatch_update(
        state.clone(),
        callback_update(3, 2201, 2201, menu_msg, "hub:favsearch", None),
    )
    .await;
    let calls = mock.take();
    let prompt = find_rich_send(&calls).expect("rich prompt sent");
    let prompt_html = rich_html(prompt);
    assert!(
        prompt_html.starts_with("<h3>🔍 搜索收藏</h3>"),
        "{prompt_html}"
    );
    assert!(prompt_html.contains("在 5 位收藏中查找"), "{prompt_html}");
    assert!(
        prompt_html.contains("<footer>💡 输入后直接发送；点按「取消」退出</footer>"),
        "{prompt_html}"
    );
    assert_eq!(
        button_rows(prompt),
        vec![vec![(
            "取消".to_string(),
            "hub:favsearchcancel".to_string()
        )]]
    );
    assert!(javbot_core::handlers::favorites::has_pending_fav_search(
        2201
    ));

    // Keyword matching an alias (case-insensitive) -> plain HTML result, local match.
    dispatch_update(state.clone(), message_update(4, 2201, 2201, 4, "saika")).await;
    let calls = mock.take();
    assert!(
        !has_method(&calls, "sendRichMessage"),
        "result is plain HTML: {calls:?}"
    );
    let sent = find_plain_send(&calls).expect("results sent as plain HTML");
    let html = html_text(sent);
    assert!(html.starts_with("<b>🔍 搜索收藏</b>"), "{html}");
    assert!(html.contains("关键词：<code>saika</code>"), "{html}");
    assert!(html.contains("<b>01</b>  <code>河北彩花</code>"), "{html}");
    assert!(
        !html.contains("<h3>") && !html.contains("<p>") && !html.contains("<footer>"),
        "{html}"
    );
    assert!(!javbot_core::handlers::favorites::has_pending_fav_search(
        2201
    ));
    let rows = button_rows(sent);
    // 河北彩花 is the newest favorite -> global position 1.
    assert_eq!(
        rows[0],
        vec![(
            "01".to_string(),
            "nav:page:favlist:page:1:sort:date".to_string()
        )]
    );
    let results_msg = sent_msg_id(&state, 2201);
    // Actions: 重新搜索 (primary) + 收藏目录; 全网搜索 (act:search) + 主菜单.
    assert_eq!(
        rows[1],
        vec![
            ("🔄 重新搜索".to_string(), "hub:favsearch".to_string()),
            (
                "⬅️ 收藏目录".to_string(),
                "nav:page:favindex:page:1:sort:date".to_string()
            ),
        ]
    );
    assert_eq!(
        rows[2][1],
        ("主菜单".to_string(), "nav:page:menu".to_string())
    );
    assert_eq!(rows[2][0].0, "🌐 全网搜索");
    assert!(rows[2][0].1.starts_with("act:search:"), "{rows:?}");
    let search_token = rows[2][0].1.strip_prefix("act:").unwrap();
    assert_eq!(
        state
            .callback
            .resolve_callback("search", search_token, false)
            .as_deref(),
        Some("saika")
    );
    // No network / no history / no stats from the local search.
    assert!(
        state
            .favorites
            .get_recent_favorite_queries(2201, 50)
            .await
            .is_empty()
    );
    assert_eq!(state.favorites.get_stat("total_searches").await, None);

    // Clicking the number opens the matching card (global position 1).
    dispatch_update(
        state.clone(),
        callback_update(
            5,
            2201,
            2201,
            results_msg,
            "nav:page:favlist:page:1:sort:date",
            None,
        ),
    )
    .await;
    let calls = mock.take();
    // A favorite card is rendered for the clicked entry (photo or text form).
    assert!(
        calls.iter().any(|c| matches!(
            c.method.as_str(),
            "sendPhoto" | "editMessageMedia" | "sendMessage" | "editMessageText"
        )),
        "favorite card sent: {calls:?}"
    );

    // Empty result for an unmatched keyword.
    dispatch_update(
        state.clone(),
        callback_update(6, 2201, 2201, results_msg, "hub:favsearch", None),
    )
    .await;
    let calls = mock.take();
    assert!(find_rich_send(&calls).is_some());
    dispatch_update(
        state.clone(),
        message_update(7, 2201, 2201, 7, "zzz<unknown>"),
    )
    .await;
    let calls = mock.take();
    let sent = find_plain_send(&calls).expect("empty result sent");
    let html = html_text(sent);
    assert!(html.contains("<b>🔍 搜索收藏</b>"), "{html}");
    assert!(
        html.contains("关键词：<code>zzz&lt;unknown&gt;</code>"),
        "{html}"
    );
    assert!(html.contains("<i>❌ 没有找到匹配的收藏</i>"), "{html}");
    assert!(
        html.contains("<i>💡 换个名字或别名再试，也可以直接全网搜索</i>"),
        "{html}"
    );
    let rows = button_rows(sent);
    assert_eq!(rows.len(), 2, "no number grid on empty results: {rows:?}");
    assert_eq!(
        rows[0],
        vec![
            ("🔄 重新搜索".to_string(), "hub:favsearch".to_string()),
            (
                "⬅️ 收藏目录".to_string(),
                "nav:page:favindex:page:1:sort:date".to_string()
            ),
        ]
    );
    assert_eq!(
        rows[1][1],
        ("主菜单".to_string(), "nav:page:menu".to_string())
    );
    assert!(rows[1][0].1.starts_with("act:search:"));
    let empty_msg = sent_msg_id(&state, 2201);

    // 重新搜索 re-enters the pending prompt; 取消 returns to the index page 1.
    dispatch_update(
        state.clone(),
        callback_update(8, 2201, 2201, empty_msg, "hub:favsearch", None),
    )
    .await;
    let calls = mock.take();
    assert!(android_is_not_used_placeholder(&calls));
    assert!(javbot_core::handlers::favorites::has_pending_fav_search(
        2201
    ));
    let cancel_msg = sent_msg_id(&state, 2201);
    dispatch_update(
        state.clone(),
        callback_update(9, 2201, 2201, cancel_msg, "hub:favsearchcancel", None),
    )
    .await;
    let calls = mock.take();
    assert!(!javbot_core::handlers::favorites::has_pending_fav_search(
        2201
    ));
    assert!(!has_method(&calls, "sendRichMessage"));
    let back = find_plain_send(&calls)
        .or_else(|| find_plain_edit(&calls))
        .expect("cancel returns to index");
    let html = html_text(back);
    assert!(html.starts_with("<b>⭐ 我的收藏</b>"), "{html}");
    assert!(html.contains("共 5 位"), "{html}");
    assert_eq!(button_rows(back)[0][0].0, "01");
}

fn android_is_not_used_placeholder(calls: &[MockCall]) -> bool {
    calls.iter().any(|c| c.method == "sendRichMessage")
}

#[tokio::test]
async fn favorites_search_pending_clears_on_commands_and_other_callbacks() {
    let mock = MockTelegram::start().await;
    let dir = TempDir::new().unwrap();
    let state = test_state(&mock, &dir).await;
    state.favorites.set_user_language(2301, "zh_CN").await;
    add_favorites(2301, &state, 3).await;
    dispatch_update(state.clone(), message_update(1, 2301, 2301, 1, "/myfav")).await;
    let calls = mock.take();
    let menu_msg = sent_msg_id(&state, 2301);
    assert!(find_plain_send(&calls).is_some());

    // Pending cleared by any other callback: a normal text is not a favorites search.
    dispatch_update(
        state.clone(),
        callback_update(2, 2301, 2301, menu_msg, "hub:favsearch", None),
    )
    .await;
    let calls = mock.take();
    assert!(find_rich_send(&calls).is_some());
    assert!(javbot_core::handlers::favorites::has_pending_fav_search(
        2301
    ));
    dispatch_update(
        state.clone(),
        callback_update(3, 2301, 2301, menu_msg, "hub:collection", None),
    )
    .await;
    assert!(!javbot_core::handlers::favorites::has_pending_fav_search(
        2301
    ));
    let _ = mock.take();
    // Intercept network by running the text through handle_fav_search_text only.
    let update = message_update(4, 2301, 2301, 4, "Actress 000");
    let msg = update.message.as_ref().unwrap();
    assert!(
        !javbot_core::handlers::favorites::handle_fav_search_text(&state, &update, msg, 2301).await,
        "pending must be cleared after another callback"
    );

    // Pending cleared by any / command.
    dispatch_update(
        state.clone(),
        callback_update(5, 2301, 2301, menu_msg, "hub:favsearch", None),
    )
    .await;
    assert!(javbot_core::handlers::favorites::has_pending_fav_search(
        2301
    ));
    let _ = mock.take();
    dispatch_update(state.clone(), message_update(6, 2301, 2301, 6, "/help")).await;
    let _ = mock.take();
    assert!(!javbot_core::handlers::favorites::has_pending_fav_search(
        2301
    ));
    let update = message_update(7, 2301, 2301, 7, "Actress 000");
    let msg = update.message.as_ref().unwrap();
    assert!(
        !javbot_core::handlers::favorites::handle_fav_search_text(&state, &update, msg, 2301).await,
        "pending must be cleared after a command"
    );

    // Pending is per user/chat: another user's text does not consume it, stale TTL does not match.
    dispatch_update(
        state.clone(),
        callback_update(8, 2301, 2301, menu_msg, "hub:favsearch", None),
    )
    .await;
    assert!(javbot_core::handlers::favorites::has_pending_fav_search(
        2301
    ));
    let other = message_update(9, 2302, 2302, 9, "Actress 000");
    assert!(
        !javbot_core::handlers::favorites::handle_fav_search_text(
            &state,
            &other,
            other.message.as_ref().unwrap(),
            2302
        )
        .await
    );
    // A pending in another chat never matches the same user's text elsewhere.
    let other_chat = message_update(10, 2301, 2399, 10, "Actress 000");
    assert!(
        !javbot_core::handlers::favorites::handle_fav_search_text(
            &state,
            &other_chat,
            other_chat.message.as_ref().unwrap(),
            2301
        )
        .await
    );
    // Original pending is still alive and consumes the keyword in the right chat.
    let right = message_update(11, 2301, 2301, 11, "彩花");
    assert!(
        javbot_core::handlers::favorites::handle_fav_search_text(
            &state,
            &right,
            right.message.as_ref().unwrap(),
            2301
        )
        .await
    );
    assert!(!javbot_core::handlers::favorites::has_pending_fav_search(
        2301
    ));
    // Empty keyword never consumes.
    dispatch_update(
        state.clone(),
        callback_update(12, 2301, 2301, menu_msg, "hub:favsearch", None),
    )
    .await;
    let blank = message_update(13, 2301, 2301, 13, "   ");
    assert!(
        !javbot_core::handlers::favorites::handle_fav_search_text(
            &state,
            &blank,
            blank.message.as_ref().unwrap(),
            2301
        )
        .await
    );
    assert!(javbot_core::handlers::favorites::has_pending_fav_search(
        2301
    ));
    javbot_core::handlers::favorites::clear_fav_search(2301);
}
