// Each test binary uses its own part of the fake.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use analytics_telegram::{BotToken, ChatId, Telegram, UserId};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::sync::watch;

// The Bot API on loopback, for the one bot it knows by its token: it keeps every request, answers each method as
// Telegram does or as a test scripts it, and holds a long poll until an update is pushed or its timeout passes.
pub struct FakeBotApi {
    pub url: String,
    bot: Arc<Bot>,
}

struct Bot {
    token: String,
    state: Mutex<BotState>,
    pushed: watch::Sender<u64>,
}

#[derive(Default)]
struct BotState {
    requests: Vec<(String, Value, Instant)>,
    replies: HashMap<String, VecDeque<(u16, String, Duration)>>,
    updates: Vec<Value>,
    tail: i64,
    sent: i64,
}

impl FakeBotApi {
    pub const TOKEN: &str = "123456:fake-token_ABC";
    pub const CHAT: i64 = -1001234;
    pub const OWNER: i64 = 424242424;

    pub fn start() -> Self {
        Self::for_bot(Self::TOKEN)
    }

    // The fake for the bot `token` names. Its server's thread holds a TRACE subscriber that discards, so no callsite's
    // interest is cached as never.
    pub fn for_bot(token: &str) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let bot = Arc::new(Bot {
            token: token.into(),
            state: Mutex::default(),
            pushed: watch::channel(0).0,
        });
        let app = Router::new()
            .route("/{bot}/{method}", post(serve))
            .with_state(Arc::clone(&bot));
        std::thread::spawn(move || {
            let discard = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::TRACE)
                .with_writer(io::sink)
                .finish();
            let _subscriber = tracing::subscriber::set_default(discard);
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                axum::serve(listener, app).await.unwrap();
            });
        });
        Self { url, bot }
    }

    pub fn telegram(&self) -> Telegram {
        Telegram::new(
            &self.url,
            BotToken::new(self.bot.token.clone()),
            ChatId(Self::CHAT),
            UserId(Self::OWNER),
        )
        .unwrap()
    }

    pub fn reply(&self, method: &str, status: u16, body: &str) {
        self.reply_after(method, status, body, Duration::ZERO);
    }

    pub fn reply_after(&self, method: &str, status: u16, body: &str, delay: Duration) {
        let mut state = self.bot.state.lock().unwrap();
        let replies = state.replies.entry(method.into()).or_default();
        replies.push_back((status, body.into(), delay));
    }

    // Drops every scripted reply not given yet, so each method answers as Telegram does again.
    pub fn heal(&self) {
        self.bot.state.lock().unwrap().replies.clear();
    }

    pub fn push(&self, update: Value) {
        let mut state = self.bot.state.lock().unwrap();
        state.tail = state.tail.max(update["update_id"].as_i64().unwrap() + 1);
        state.updates.push(update);
        drop(state);
        self.bot.pushed.send_modify(|count| *count += 1);
    }

    pub fn requests(&self) -> Vec<(String, Value)> {
        let state = self.bot.state.lock().unwrap();
        let requests = state.requests.iter();
        requests
            .map(|(method, body, _)| (method.clone(), body.clone()))
            .collect()
    }

    // Each request's method and the instant it arrived.
    pub fn arrivals(&self) -> Vec<(String, Instant)> {
        let state = self.bot.state.lock().unwrap();
        let requests = state.requests.iter();
        requests
            .map(|(method, _, at)| (method.clone(), *at))
            .collect()
    }

    pub fn gaps(&self) -> Vec<Duration> {
        let state = self.bot.state.lock().unwrap();
        let arrivals: Vec<Instant> = state.requests.iter().map(|(_, _, at)| *at).collect();
        arrivals.windows(2).map(|pair| pair[1] - pair[0]).collect()
    }

    pub async fn wait_for_requests(&self, count: usize) {
        for _ in 0..500 {
            if self.requests().len() >= count {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!(
            "the fake Bot API saw {} requests within 5 s, not {count}",
            self.requests().len()
        );
    }
}

impl Bot {
    async fn updates(&self, body: &Value) -> Value {
        let offset = body["offset"].as_i64().unwrap_or(0);
        let wait = Duration::from_secs(body["timeout"].as_u64().unwrap_or(0));
        let deadline = tokio::time::Instant::now() + wait;
        let mut pushed = self.pushed.subscribe();
        loop {
            let pending = {
                let mut state = self.state.lock().unwrap();
                // Like telegram-bot-api: an offset more than ten past the queue's tail reads from its head.
                let from = if offset > state.tail + 10 {
                    i64::MIN
                } else {
                    offset
                };
                state
                    .updates
                    .retain(|update| update["update_id"].as_i64() >= Some(from));
                state.updates.clone()
            };
            if !pending.is_empty()
                || tokio::time::timeout_at(deadline, pushed.changed())
                    .await
                    .is_err()
            {
                return Value::Array(pending);
            }
        }
    }
}

async fn serve(
    State(bot): State<Arc<Bot>>,
    Path((path, method)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    if path != format!("bot{}", bot.token) {
        let refusal = r#"{"ok":false,"error_code":404,"description":"Not Found"}"#;
        return (StatusCode::NOT_FOUND, refusal).into_response();
    }
    let scripted = {
        let mut state = bot.state.lock().unwrap();
        state
            .requests
            .push((method.clone(), body.clone(), Instant::now()));
        state.replies.get_mut(&method).and_then(VecDeque::pop_front)
    };
    if let Some((status, text, delay)) = scripted {
        tokio::time::sleep(delay).await;
        return (StatusCode::from_u16(status).unwrap(), text).into_response();
    }
    let result = match method.as_str() {
        "sendMessage" => {
            let mut state = bot.state.lock().unwrap();
            state.sent += 1;
            json!({"message_id": 500 + state.sent, "date": 1, "chat": {"id": body["chat_id"], "type": "group"}, "text": "as shown"})
        }
        "editMessageText" => {
            json!({"message_id": body["message_id"], "date": 1, "chat": {"id": body["chat_id"], "type": "group"}, "text": "as shown"})
        }
        "getUpdates" => bot.updates(&body).await,
        _ => json!(true),
    };
    let answer = json!({"ok": true, "result": result}).to_string();
    (StatusCode::OK, answer).into_response()
}
