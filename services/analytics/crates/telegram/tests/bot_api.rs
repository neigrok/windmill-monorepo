use std::collections::{HashMap, VecDeque};
use std::fmt::{Debug, Display};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use analytics_telegram::{
    Acknowledgement, AlertId, BotToken, ChatId, Failure, Ignored, Message, MessageId, Offset,
    SetupFailure, Sound, Telegram, Updates, UserId,
};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::sync::watch;
use tracing::subscriber::DefaultGuard;
use tracing_subscriber::fmt::MakeWriter;

static_assertions::assert_not_impl_any!(BotToken: Debug, Display);
static_assertions::assert_not_impl_any!(Telegram: Debug, Display);
static_assertions::assert_not_impl_any!(ChatId: Debug, Display);
static_assertions::assert_not_impl_any!(UserId: Debug, Display);
static_assertions::assert_not_impl_any!(Message: Debug, Display);
static_assertions::assert_impl_all!(Telegram: Send, Sync);

// Every thread here holds a TRACE subscriber before its first event, so no callsite's interest is cached as never.
struct FakeBotApi {
    url: String,
    bot: Arc<Bot>,
    logs: Captured,
    _subscriber: DefaultGuard,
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
    fn start() -> Self {
        let (logs, subscriber) = Captured::install();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let bot = Arc::new(Bot {
            token: "123456:fake-token_ABC".into(),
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
        Self {
            url,
            bot,
            logs,
            _subscriber: subscriber,
        }
    }

    fn telegram(&self) -> Telegram {
        Telegram::new(
            &self.url,
            BotToken::new(self.bot.token.clone()),
            ChatId(-1001234),
            UserId(424242424),
        )
        .unwrap()
    }

    fn reply(&self, method: &str, status: u16, body: &str) {
        self.reply_after(method, status, body, Duration::ZERO);
    }

    fn reply_after(&self, method: &str, status: u16, body: &str, delay: Duration) {
        let mut state = self.bot.state.lock().unwrap();
        let replies = state.replies.entry(method.into()).or_default();
        replies.push_back((status, body.into(), delay));
    }

    fn push(&self, update: Value) {
        let mut state = self.bot.state.lock().unwrap();
        state.tail = state.tail.max(update["update_id"].as_i64().unwrap() + 1);
        state.updates.push(update);
        drop(state);
        self.bot.pushed.send_modify(|count| *count += 1);
    }

    fn requests(&self) -> Vec<(String, Value)> {
        let state = self.bot.state.lock().unwrap();
        let requests = state.requests.iter();
        requests
            .map(|(method, body, _)| (method.clone(), body.clone()))
            .collect()
    }

    fn gaps(&self) -> Vec<Duration> {
        let state = self.bot.state.lock().unwrap();
        let arrivals: Vec<Instant> = state.requests.iter().map(|(_, _, at)| *at).collect();
        arrivals.windows(2).map(|pair| pair[1] - pair[0]).collect()
    }

    async fn wait_for_requests(&self, count: usize) {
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

fn callback(update_id: i64, query: &str, from: i64, chat: i64, data: &str) -> Value {
    json!({
        "update_id": update_id,
        "callback_query": {
            "id": query,
            "from": {"id": from, "is_bot": false, "first_name": "Someone", "username": "someone_named"},
            "message": {
                "message_id": 501,
                "date": 1,
                "chat": {"id": chat, "type": "group", "title": "Somewhere Group"},
                "text": "an alert"
            },
            "chat_instance": "instance",
            "data": data
        }
    })
}

fn get_updates(offset: i64) -> (String, Value) {
    (
        "getUpdates".into(),
        json!({"offset": offset, "timeout": 50, "allowed_updates": ["callback_query"]}),
    )
}

fn answer(query: &str) -> (String, Value) {
    (
        "answerCallbackQuery".into(),
        json!({"callback_query_id": query}),
    )
}

fn delete_webhook() -> (String, Value) {
    ("deleteWebhook".into(), json!({}))
}

fn logged(level: &str, message: &str, fields: Value) -> Value {
    let mut line = json!({
        "level": level,
        "target": "analytics_telegram::client",
        "message": message,
        "product": "analytics",
    });
    let fields = fields.as_object().unwrap().clone();
    line.as_object_mut().unwrap().extend(fields);
    line
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Captured;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

impl Captured {
    fn install() -> (Self, DefaultGuard) {
        let _ = tracing_log::LogTracer::init();
        let captured = Self::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .without_time()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(captured.clone())
            .finish();
        (captured, tracing::subscriber::set_default(subscriber))
    }

    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    fn lines(&self) -> Vec<Value> {
        let text = self.text();
        let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
        let ours = lines.filter(|line: &Value| line["target"] == "analytics_telegram::client");
        ours.map(|mut line| {
            let duration = line.as_object_mut().unwrap().remove("duration_ms");
            assert!(duration.is_some_and(|duration| duration.is_u64()));
            line
        })
        .collect()
    }
}

#[tokio::test]
async fn a_send_escapes_hostile_text_and_carries_the_acknowledge_button() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    let message = Message::new()
        .bold("<script>alert(1)</script>")
        .text(" & &amp; \"quoted\" 'single'")
        .line()
        .italic("a > b")
        .code("x<y")
        .text(42)
        .acknowledge(AlertId(u64::MAX));

    let sent = telegram.send(&message, Sound::Off).await;

    assert_eq!(sent, Ok(MessageId(501)));
    assert_eq!(
        fake.requests(),
        vec![(
            "sendMessage".into(),
            json!({
                "chat_id": -1001234,
                "text": "<b>&lt;script&gt;alert(1)&lt;/script&gt;</b> &amp; &amp;amp; &quot;quoted&quot; 'single'\n<i>a &gt; b</i><code>x&lt;y</code>42",
                "parse_mode": "HTML",
                "disable_notification": true,
                "reply_markup": {"inline_keyboard": [[{"text": "Acknowledge", "callback_data": "18446744073709551615"}]]}
            })
        )]
    );
    assert_eq!(
        fake.logs.lines(),
        vec![logged(
            "INFO",
            "sent",
            json!({"operation": "sink.send", "loud": false, "outcome": "sent"})
        )]
    );
}

#[tokio::test]
async fn sound_rings_only_when_asked() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    let message = Message::new().text("free_day at 92%");

    let loud = telegram.send(&message, Sound::On).await;
    let quiet = telegram.send(&message, Sound::Off).await;

    assert_eq!((loud, quiet), (Ok(MessageId(501)), Ok(MessageId(502))));
    assert_eq!(
        fake.requests(),
        vec![
            (
                "sendMessage".into(),
                json!({"chat_id": -1001234, "text": "free_day at 92%", "parse_mode": "HTML", "disable_notification": false})
            ),
            (
                "sendMessage".into(),
                json!({"chat_id": -1001234, "text": "free_day at 92%", "parse_mode": "HTML", "disable_notification": true})
            ),
        ]
    );
    assert_eq!(
        fake.logs.lines(),
        vec![
            logged(
                "INFO",
                "sent",
                json!({"operation": "sink.send", "loud": true, "outcome": "sent"})
            ),
            logged(
                "INFO",
                "sent",
                json!({"operation": "sink.send", "loud": false, "outcome": "sent"})
            ),
        ]
    );
}

#[tokio::test]
async fn an_edit_keeps_or_removes_the_button_and_an_unchanged_message_is_success() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    let open = Message::new().text("open").acknowledge(AlertId(7));
    let resolved = Message::new().text("resolved");

    let kept = telegram.edit(MessageId(501), &open).await;
    let removed = telegram.edit(MessageId(501), &resolved).await;
    fake.reply(
        "editMessageText",
        400,
        r#"{"ok":false,"error_code":400,"description":"Bad Request: message is not modified: specified new message content and reply markup are exactly the same as a current content and reply markup of the message"}"#,
    );
    let unchanged = telegram.edit(MessageId(501), &resolved).await;

    assert_eq!([kept, removed, unchanged], [Ok(()), Ok(()), Ok(())]);
    let button = json!({"inline_keyboard": [[{"text": "Acknowledge", "callback_data": "7"}]]});
    assert_eq!(
        fake.requests(),
        vec![
            (
                "editMessageText".into(),
                json!({"chat_id": -1001234, "message_id": 501, "text": "open", "parse_mode": "HTML", "reply_markup": button})
            ),
            (
                "editMessageText".into(),
                json!({"chat_id": -1001234, "message_id": 501, "text": "resolved", "parse_mode": "HTML"})
            ),
            (
                "editMessageText".into(),
                json!({"chat_id": -1001234, "message_id": 501, "text": "resolved", "parse_mode": "HTML"})
            ),
        ]
    );
    let edited = |outcome: &str| {
        logged(
            "INFO",
            "edited",
            json!({"operation": "sink.edit", "outcome": outcome}),
        )
    };
    assert_eq!(
        fake.logs.lines(),
        vec![edited("edited"), edited("edited"), edited("unchanged")]
    );
}

#[tokio::test]
async fn a_message_without_visible_text_is_refused_as_empty_without_a_request() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();

    let refused = [
        telegram.send(&Message::new(), Sound::On).await,
        telegram
            .send(&Message::new().bold("").acknowledge(AlertId(7)), Sound::Off)
            .await,
        telegram
            .send(&Message::new().text(" \t").line().code(""), Sound::Off)
            .await,
    ];
    let edited = telegram
        .edit(MessageId(501), &Message::new().italic("\n"))
        .await;

    assert_eq!(refused, [Err(Failure::Empty); 3]);
    assert_eq!(edited, Err(Failure::Empty));
    assert_eq!(fake.requests(), vec![]);
    let failed = |loud: bool| {
        logged(
            "WARN",
            "failed",
            json!({"operation": "sink.send", "loud": loud, "outcome": "failed", "cause": "empty"}),
        )
    };
    assert_eq!(
        fake.logs.lines(),
        vec![
            failed(true),
            failed(false),
            failed(false),
            logged(
                "WARN",
                "failed",
                json!({"operation": "sink.edit", "outcome": "failed", "cause": "empty"})
            ),
        ]
    );
}

#[tokio::test]
async fn messages_to_the_chat_leave_one_second_apart_across_send_and_edit() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    let message = Message::new().text("paced");

    let (first, edited, second) = tokio::join!(
        telegram.send(&message, Sound::Off),
        telegram.edit(MessageId(501), &message),
        telegram.send(&message, Sound::Off),
    );

    assert_eq!(
        (first.is_ok(), edited, second.is_ok()),
        (true, Ok(()), true)
    );
    let mut methods: Vec<String> = fake
        .requests()
        .into_iter()
        .map(|(method, _)| method)
        .collect();
    methods.sort();
    assert_eq!(methods, ["editMessageText", "sendMessage", "sendMessage"]);
    let gaps = fake.gaps();
    assert_eq!(gaps.len(), 2);
    assert!(
        gaps.iter()
            .all(|gap| *gap >= Duration::from_millis(950) && *gap < Duration::from_millis(1800)),
        "{gaps:?}"
    );
}

#[tokio::test]
async fn a_short_429_holds_every_message_until_its_retry_after() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    let message = Message::new().text("held");
    fake.reply(
        "sendMessage",
        429,
        r#"{"ok":false,"error_code":429,"description":"Too Many Requests: retry after 2","parameters":{"retry_after":2}}"#,
    );

    let limited = telegram.send(&message, Sound::Off).await;
    let edited = telegram.edit(MessageId(501), &message).await;

    assert_eq!((limited, edited), (Err(Failure::Status(429)), Ok(())));
    let gaps = fake.gaps();
    assert_eq!(gaps.len(), 1);
    assert!(
        gaps[0] >= Duration::from_millis(1950) && gaps[0] < Duration::from_millis(2800),
        "{gaps:?}"
    );
    assert_eq!(
        fake.logs.lines(),
        vec![
            logged(
                "WARN",
                "failed",
                json!({"operation": "sink.send", "loud": false, "outcome": "failed", "cause": "status_429", "retry_after_s": 2})
            ),
            logged(
                "INFO",
                "edited",
                json!({"operation": "sink.edit", "outcome": "edited"})
            ),
        ]
    );
}

#[tokio::test]
async fn a_long_429_refuses_every_message_at_once_without_a_request() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    let message = Message::new().text("held");
    fake.reply(
        "sendMessage",
        429,
        r#"{"ok":false,"error_code":429,"description":"Too Many Requests: retry after 7200","parameters":{"retry_after":7200}}"#,
    );

    let limited = telegram.send(&message, Sound::On).await;
    let started = Instant::now();
    let bound = Duration::from_secs(1);
    let sent = tokio::time::timeout(bound, telegram.send(&message, Sound::On)).await;
    let edited = tokio::time::timeout(bound, telegram.edit(MessageId(501), &message)).await;
    let refused_in = started.elapsed();

    assert_eq!(limited, Err(Failure::Status(429)));
    assert_eq!(
        (sent, edited),
        (Ok(Err(Failure::Status(429))), Ok(Err(Failure::Status(429))))
    );
    assert!(refused_in < Duration::from_millis(100), "{refused_in:?}");
    assert_eq!(fake.requests().len(), 1);
    assert_eq!(
        fake.logs.lines(),
        vec![
            logged(
                "WARN",
                "failed",
                json!({"operation": "sink.send", "loud": true, "outcome": "failed", "cause": "status_429", "retry_after_s": 7200})
            ),
            logged(
                "WARN",
                "failed",
                json!({"operation": "sink.send", "loud": true, "outcome": "failed", "cause": "status_429"})
            ),
            logged(
                "WARN",
                "failed",
                json!({"operation": "sink.edit", "outcome": "failed", "cause": "status_429"})
            ),
        ]
    );
}

#[tokio::test]
async fn telegrams_named_refusals_map_to_their_own_causes() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    let message = Message::new().text("refused");
    for (status, description) in [
        (400, "Bad Request: chat not found"),
        (400, "Bad Request: message is too long"),
        (
            400,
            "Bad Request: can't parse entities: Unsupported start tag \"q\" at byte offset 0",
        ),
        (400, "Bad Request: message text is empty"),
        (403, "Forbidden: bot was blocked by the user"),
        (403, "Forbidden: bot was kicked from the group chat"),
        (
            400,
            "Bad Request: group chat was upgraded to a supergroup chat",
        ),
    ] {
        let body = json!({"ok": false, "error_code": status, "description": description});
        fake.reply("sendMessage", status, &body.to_string());
    }
    for description in [
        "Bad Request: message to edit not found",
        "Bad Request: message can't be edited",
    ] {
        let body = json!({"ok": false, "error_code": 400, "description": description});
        fake.reply("editMessageText", 400, &body.to_string());
    }

    let mut failures = Vec::new();
    for _ in 0..7 {
        failures.push(telegram.send(&message, Sound::Off).await.unwrap_err());
    }
    for _ in 0..2 {
        failures.push(telegram.edit(MessageId(501), &message).await.unwrap_err());
    }

    assert_eq!(
        failures,
        [
            Failure::ChatNotFound,
            Failure::TooLong,
            Failure::Parse,
            Failure::Empty,
            Failure::Blocked,
            Failure::Status(403),
            Failure::Status(400),
            Failure::MessageGone,
            Failure::MessageGone,
        ]
    );
    let causes = [
        "chat_not_found",
        "too_long",
        "parse",
        "empty",
        "blocked",
        "status_403",
        "status_400",
        "message_gone",
        "message_gone",
    ];
    let shown: Vec<String> = failures.iter().map(ToString::to_string).collect();
    assert_eq!(shown, causes);
    let mut expected: Vec<Value> = causes[..7]
        .iter()
        .map(|cause| logged("WARN", "failed", json!({"operation": "sink.send", "loud": false, "outcome": "failed", "cause": cause})))
        .collect();
    expected.extend(causes[7..].iter().map(|cause| {
        logged(
            "WARN",
            "failed",
            json!({"operation": "sink.edit", "outcome": "failed", "cause": cause}),
        )
    }));
    assert_eq!(fake.logs.lines(), expected);
    let logs = fake.logs.text();
    for description in [
        "Bad Request",
        "Forbidden",
        "kicked",
        "upgraded",
        "byte offset",
    ] {
        assert!(
            !logs.contains(description),
            "the logs hold {description}:\n{logs}"
        );
    }
}

#[tokio::test]
async fn a_revoked_token_a_server_error_and_a_malformed_body_map_to_their_causes() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    let message = Message::new().text("refused");
    fake.reply(
        "sendMessage",
        401,
        r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#,
    );
    fake.reply(
        "sendMessage",
        502,
        "<html><body>502 Bad Gateway</body></html>",
    );
    fake.reply("sendMessage", 200, r#"{"ok":true,"result":"#);
    fake.reply("sendMessage", 200, r#"{"ok":true,"result":{"date":1}}"#);

    let mut failures = Vec::new();
    for _ in 0..4 {
        failures.push(telegram.send(&message, Sound::Off).await.unwrap_err());
    }

    assert_eq!(
        failures,
        [
            Failure::Status(401),
            Failure::Status(502),
            Failure::Decode,
            Failure::Decode
        ]
    );
    let causes: Vec<String> = failures.iter().map(ToString::to_string).collect();
    assert_eq!(causes, ["status_401", "status_502", "decode", "decode"]);
    let failed = |cause: &str| {
        logged(
            "WARN",
            "failed",
            json!({"operation": "sink.send", "loud": false, "outcome": "failed", "cause": cause}),
        )
    };
    assert_eq!(
        fake.logs.lines(),
        vec![
            failed("status_401"),
            failed("status_502"),
            failed("decode"),
            failed("decode")
        ]
    );
}

#[tokio::test]
async fn a_connection_cut_mid_body_fails_as_connect() {
    let (logs, _subscriber) = Captured::install();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut buffer = [0u8; 4096];
        while !request.ends_with(b"}") {
            let read = stream.read(&mut buffer).unwrap();
            request.extend_from_slice(&buffer[..read]);
        }
        let cut = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"ok\":";
        stream.write_all(cut).unwrap();
    });
    let telegram = Telegram::new(
        &url,
        BotToken::new("123456:fake-token_ABC".into()),
        ChatId(-1001234),
        UserId(424242424),
    )
    .unwrap();

    let sent = telegram.send(&Message::new().text("cut"), Sound::Off).await;

    assert_eq!(sent, Err(Failure::Connect));
    assert_eq!(
        logs.lines(),
        vec![logged(
            "WARN",
            "failed",
            json!({"operation": "sink.send", "loud": false, "outcome": "failed", "cause": "connect"})
        )]
    );
}

#[tokio::test]
async fn a_request_that_outlasts_its_timeout_fails_as_timeout() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    fake.reply_after(
        "sendMessage",
        200,
        r#"{"ok":true,"result":{"message_id":501}}"#,
        Duration::from_secs(15),
    );
    let started = Instant::now();

    let sent = telegram
        .send(&Message::new().text("slow"), Sound::Off)
        .await;

    assert_eq!(sent, Err(Failure::Timeout));
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(10) && elapsed < Duration::from_secs(12),
        "{elapsed:?}"
    );
    assert_eq!(
        fake.logs.lines(),
        vec![logged(
            "WARN",
            "failed",
            json!({"operation": "sink.send", "loud": false, "outcome": "failed", "cause": "timeout"})
        )]
    );
}

#[tokio::test]
async fn a_failed_request_shows_its_token_nowhere() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let unreachable = Telegram::new(
        &format!("http://{closed}"),
        BotToken::new("123456:fake-token_ABC".into()),
        ChatId(-1001234),
        UserId(424242424),
    )
    .unwrap();
    fake.reply(
        "sendMessage",
        401,
        r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#,
    );
    fake.reply("sendMessage", 200, r#"{"ok":true,"result":"#);
    fake.reply_after("sendMessage", 200, "{}", Duration::from_secs(15));
    let message = Message::new().text("never delivered");

    let mut failures = vec![unreachable.send(&message, Sound::On).await.unwrap_err()];
    for _ in 0..3 {
        failures.push(telegram.send(&message, Sound::On).await.unwrap_err());
    }

    assert_eq!(
        failures,
        [
            Failure::Connect,
            Failure::Status(401),
            Failure::Decode,
            Failure::Timeout
        ]
    );
    let shown: Vec<String> = failures
        .iter()
        .map(|failure| format!("{failure} {failure:?} {:?}", Err::<(), _>(*failure)))
        .collect();
    assert_eq!(
        shown,
        [
            "connect Connect Err(Connect)",
            "status_401 Status(401) Err(Status(401))",
            "decode Decode Err(Decode)",
            "timeout Timeout Err(Timeout)"
        ]
    );
    let logs = fake.logs.text();
    for secret in ["123456:fake-token_ABC", "fake-token_ABC", "/bot123456"] {
        assert!(!logs.contains(secret), "the logs hold {secret}:\n{logs}");
    }
    assert_eq!(fake.logs.lines().len(), 4);
}

#[tokio::test]
async fn a_token_or_an_api_that_would_bend_the_url_is_refused_by_its_cause() {
    let (logs, _subscriber) = Captured::install();
    let built = |api: &str, token: &str| {
        Telegram::new(api, BotToken::new(token.into()), ChatId(1), UserId(1)).map(|_| ())
    };

    let outcomes = [
        built(Telegram::API, "123456:ABC-def_789"),
        built("http://127.0.0.1:1/", "123456:ABC"),
        built(Telegram::API, ""),
        built(Telegram::API, "123456:ABC/../getMe"),
        built(Telegram::API, "123456:ABC?chat_id=1"),
        built(Telegram::API, "123456:ABC#fragment"),
        built("ftp://api.telegram.org", "123456:ABC"),
        built("https://api.telegram.org/?q=1", "123456:ABC"),
        built("not a url", "123456:ABC"),
    ];

    assert_eq!(
        outcomes,
        [
            Ok(()),
            Ok(()),
            Err(SetupFailure::Token),
            Err(SetupFailure::Token),
            Err(SetupFailure::Token),
            Err(SetupFailure::Token),
            Err(SetupFailure::ApiUrl),
            Err(SetupFailure::ApiUrl),
            Err(SetupFailure::ApiUrl),
        ]
    );
    let shown: Vec<String> = [SetupFailure::ApiUrl, SetupFailure::Token, SetupFailure::Tls]
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(shown, ["api_url", "token", "tls"]);
    assert_eq!(logs.lines(), Vec::<Value>::new());
}

#[tokio::test]
async fn the_first_poll_deletes_the_webhook_and_a_409_deletes_it_again() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    fake.reply("deleteWebhook", 502, "<html>Bad Gateway</html>");
    fake.push(json!({"update_id": 1, "message": {"message_id": 1, "date": 1, "chat": {"id": -1001234, "type": "group"}, "text": "hello"}}));

    let refused = telegram.poll(Offset(0)).await;
    let first = telegram.poll(Offset(0)).await;
    fake.reply(
        "getUpdates",
        409,
        r#"{"ok":false,"error_code":409,"description":"Conflict: can't use getUpdates method while webhook is active; use deleteWebhook to delete the webhook first"}"#,
    );
    let conflicted = telegram.poll(Offset(2)).await;
    fake.reply("getUpdates", 200, r#"{"ok":true,"result":[]}"#);
    let quiet = telegram.poll(Offset(2)).await;

    assert_eq!(
        [refused, conflicted],
        [Err(Failure::Status(502)), Err(Failure::Status(409))]
    );
    assert_eq!(
        (first, quiet),
        (
            Ok(Updates {
                acknowledgements: vec![],
                ignored: vec![Ignored::NotCallback],
                next: Offset(2)
            }),
            Ok(Updates {
                acknowledgements: vec![],
                ignored: vec![],
                next: Offset(2)
            }),
        )
    );
    assert_eq!(
        fake.requests(),
        vec![
            delete_webhook(),
            delete_webhook(),
            get_updates(0),
            get_updates(2),
            delete_webhook(),
            get_updates(2),
        ]
    );
    let failed = |step: &str, cause: &str| {
        logged(
            "WARN",
            "failed",
            json!({"operation": "telegram.poll", "door": "telegram", "step": step, "outcome": "failed", "cause": cause}),
        )
    };
    assert_eq!(
        fake.logs.lines(),
        vec![
            failed("delete_webhook", "status_502"),
            logged(
                "INFO",
                "ignored",
                json!({"operation": "telegram.update", "door": "telegram", "outcome": "ignored", "reason": "not_callback"})
            ),
            failed("get_updates", "status_409"),
        ]
    );
}

#[tokio::test]
async fn a_poll_after_a_quiet_week_follows_update_ids_that_restart_lower() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    fake.push(callback(
        400_000_000,
        "q-after-a-week",
        424242424,
        -1001234,
        "7",
    ));

    let first = telegram.poll(Offset(900_000_000)).await.unwrap();
    fake.push(callback(400_000_001, "q-next", 424242424, -1001234, "8"));
    let second = telegram.poll(first.next).await;

    let pressed = |alert: u64| Acknowledgement {
        alert: AlertId(alert),
        message: MessageId(501),
    };
    assert_eq!(
        first,
        Updates {
            acknowledgements: vec![pressed(7)],
            ignored: vec![],
            next: Offset(400_000_001)
        }
    );
    assert_eq!(
        second,
        Ok(Updates {
            acknowledgements: vec![pressed(8)],
            ignored: vec![],
            next: Offset(400_000_002)
        })
    );
    assert_eq!(
        fake.requests(),
        vec![
            delete_webhook(),
            get_updates(900_000_000),
            answer("q-after-a-week"),
            get_updates(400_000_001),
            answer("q-next"),
        ]
    );
}

#[tokio::test]
async fn a_poll_surfaces_only_the_owners_callbacks_in_the_owners_chat() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    fake.push(callback(10, "q-owner", 424242424, -1001234, "7"));
    fake.push(callback(11, "q-stranger", 987654321, -1001234, "8"));
    fake.push(callback(12, "q-elsewhere", 424242424, -100777666555, "9"));
    fake.push(json!({"update_id": 13, "message": {
        "message_id": 9, "date": 1,
        "from": {"id": 987654321, "is_bot": false, "first_name": "Mallory", "username": "mallory_the_stranger"},
        "chat": {"id": -1001234, "type": "group", "title": "Somewhere Group"},
        "text": "secret journal words"
    }}));
    fake.push(callback(
        14,
        "q-words",
        424242424,
        -1001234,
        "drop table alerts",
    ));
    fake.push(callback(15, "q-signed", 424242424, -1001234, "+7"));
    fake.push(json!({"update_id": 16, "callback_query": {"id": "q-shapeless", "data": "7"}}));

    let polled = telegram.poll(Offset(0)).await;

    assert_eq!(
        polled,
        Ok(Updates {
            acknowledgements: vec![Acknowledgement {
                alert: AlertId(7),
                message: MessageId(501)
            }],
            ignored: vec![
                Ignored::OtherUser,
                Ignored::OtherChat,
                Ignored::NotCallback,
                Ignored::BadData,
                Ignored::BadData,
                Ignored::BadData,
            ],
            next: Offset(17),
        })
    );
    assert_eq!(
        fake.requests(),
        vec![delete_webhook(), get_updates(0), answer("q-owner")]
    );
    let ignored = |reason: &str| {
        logged(
            "INFO",
            "ignored",
            json!({"operation": "telegram.update", "door": "telegram", "outcome": "ignored", "reason": reason}),
        )
    };
    assert_eq!(
        fake.logs.lines(),
        vec![
            logged(
                "INFO",
                "accepted",
                json!({"operation": "telegram.update", "door": "telegram", "outcome": "accepted", "answer": "answered"})
            ),
            ignored("other_user"),
            ignored("other_chat"),
            ignored("not_callback"),
            ignored("bad_data"),
            ignored("bad_data"),
            ignored("bad_data"),
        ]
    );
    let logs = fake.logs.text();
    for private in [
        "424242424",
        "1001234",
        "987654321",
        "100777666555",
        "someone_named",
        "Someone",
        "Mallory",
        "mallory_the_stranger",
        "Somewhere Group",
        "secret journal words",
        "drop table alerts",
        "q-owner",
        "q-stranger",
        "q-elsewhere",
        "q-words",
        "q-signed",
        "an alert",
    ] {
        assert!(!logs.contains(private), "the logs hold {private}:\n{logs}");
    }
}

#[tokio::test]
async fn a_repeated_callback_is_surfaced_again_even_after_a_failed_answer() {
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    fake.reply(
        "answerCallbackQuery",
        400,
        r#"{"ok":false,"error_code":400,"description":"Bad Request: query is too old and response timeout expired or query ID is invalid"}"#,
    );
    fake.push(callback(20, "q-first", 424242424, -1001234, "7"));
    fake.push(callback(21, "q-again", 424242424, -1001234, "7"));

    let polled = telegram.poll(Offset(20)).await;

    let pressed = Acknowledgement {
        alert: AlertId(7),
        message: MessageId(501),
    };
    assert_eq!(
        polled,
        Ok(Updates {
            acknowledgements: vec![pressed, pressed],
            ignored: vec![],
            next: Offset(22)
        })
    );
    assert_eq!(
        fake.requests(),
        vec![
            delete_webhook(),
            get_updates(20),
            answer("q-first"),
            answer("q-again"),
        ]
    );
    assert_eq!(
        fake.logs.lines(),
        vec![
            logged(
                "WARN",
                "accepted",
                json!({"operation": "telegram.update", "door": "telegram", "outcome": "accepted", "answer": "status_400"})
            ),
            logged(
                "INFO",
                "accepted",
                json!({"operation": "telegram.update", "door": "telegram", "outcome": "accepted", "answer": "answered"})
            ),
        ]
    );
}

#[tokio::test]
async fn a_restart_mid_poll_resumes_from_the_stored_offset_without_loss_or_replay() {
    let fake = FakeBotApi::start();
    fake.push(callback(10, "q10", 424242424, -1001234, "7"));
    fake.push(json!({"update_id": 11, "message": {"message_id": 3, "date": 1, "chat": {"id": -1001234, "type": "group"}, "text": "hello"}}));
    let before = fake.telegram();

    let polled = before.poll(Offset(0)).await.unwrap();
    let stored = polled.next;
    let in_flight = tokio::spawn(async move { before.poll(stored).await });
    fake.wait_for_requests(4).await;
    in_flight.abort();
    assert!(in_flight.await.unwrap_err().is_cancelled());
    fake.push(callback(12, "q12", 424242424, -1001234, "8"));
    fake.push(callback(13, "q13", 424242424, -1001234, "9"));
    let resumed = fake.telegram().poll(stored).await;

    let pressed = |alert: u64| Acknowledgement {
        alert: AlertId(alert),
        message: MessageId(501),
    };
    assert_eq!(
        polled,
        Updates {
            acknowledgements: vec![pressed(7)],
            ignored: vec![Ignored::NotCallback],
            next: Offset(12)
        }
    );
    assert_eq!(
        resumed,
        Ok(Updates {
            acknowledgements: vec![pressed(8), pressed(9)],
            ignored: vec![],
            next: Offset(14)
        })
    );
    assert_eq!(
        fake.requests(),
        vec![
            delete_webhook(),
            get_updates(0),
            answer("q10"),
            get_updates(12),
            delete_webhook(),
            get_updates(12),
            answer("q12"),
            answer("q13"),
        ]
    );
}
