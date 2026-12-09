use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use analytics_domain::ChatDigest;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Value, json};
use sha2::Sha256;
use tokio::time::{Instant, sleep_until};

use crate::updates::{Offset, Update, Updates};
use crate::{ChatId, Message, MessageId, UserId};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_TIMEOUT: Duration = Duration::from_secs(50);
const MESSAGE_INTERVAL: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(5);
const LONGEST_RETRY_AFTER_S: u64 = 86_400;

// Neither Debug nor Display: the token posts as the bot (§8).
pub struct BotToken(String);

impl BotToken {
    pub fn new(value: String) -> Self {
        Self(value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sound {
    Off,
    On,
}

// What an edit the sink took did: changed the message, or found it showing that already.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edit {
    Edited,
    Unchanged,
}

impl Edit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Edited => "edited",
            Self::Unchanged => "unchanged",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Timeout,
    Connect,
    Decode,
    Status(u16),
    MessageGone,
    ChatNotFound,
    TooLong,
    Parse,
    Empty,
    Blocked,
}

// The client parses every body itself, so reqwest's errors, a body cut short among them, are the transport's.
impl Failure {
    // Whether the failure is the sink's rather than one message's: a transport failure, a 5xx, a 429 or a refused token
    // stops every send until it passes, while any other refusal is the message's alone.
    pub fn stops_sending(self) -> bool {
        match self {
            Self::Timeout | Self::Connect | Self::Decode | Self::Blocked => true,
            Self::Status(code) => matches!(code, 401 | 403 | 429 | 500..=599),
            Self::MessageGone | Self::ChatNotFound | Self::TooLong | Self::Parse | Self::Empty => {
                false
            }
        }
    }

    fn transport(error: reqwest::Error) -> Self {
        let error = error.without_url();
        if error.is_timeout() {
            return Self::Timeout;
        }
        Self::Connect
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => formatter.write_str("timeout"),
            Self::Connect => formatter.write_str("connect"),
            Self::Decode => formatter.write_str("decode"),
            Self::Status(code) => write!(formatter, "status_{code}"),
            Self::MessageGone => formatter.write_str("message_gone"),
            Self::ChatNotFound => formatter.write_str("chat_not_found"),
            Self::TooLong => formatter.write_str("too_long"),
            Self::Parse => formatter.write_str("parse"),
            Self::Empty => formatter.write_str("empty"),
            Self::Blocked => formatter.write_str("blocked"),
        }
    }
}

impl std::error::Error for Failure {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupFailure {
    ApiUrl,
    Token,
    Tls,
}

impl fmt::Display for SetupFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ApiUrl => formatter.write_str("api_url"),
            Self::Token => formatter.write_str("token"),
            Self::Tls => formatter.write_str("tls"),
        }
    }
}

impl std::error::Error for SetupFailure {}

#[derive(Clone, Copy)]
enum Refusal {
    Failed(Failure),
    Limited(u64),
    Unchanged,
}

impl Refusal {
    fn failure(self) -> Failure {
        match self {
            Self::Failed(failure) => failure,
            Self::Limited(_) => Failure::Status(429),
            Self::Unchanged => Failure::Status(400),
        }
    }

    fn retry_after_s(self) -> Option<u64> {
        match self {
            Self::Limited(seconds) => Some(seconds),
            Self::Failed(_) | Self::Unchanged => None,
        }
    }
}

// Telegram names some refusals only in its description; each is matched here and never echoed.
const DESCRIBED: [(u16, &str, Failure); 7] = [
    (400, "message to edit not found", Failure::MessageGone),
    (400, "message can't be edited", Failure::MessageGone),
    (400, "chat not found", Failure::ChatNotFound),
    (400, "message is too long", Failure::TooLong),
    (400, "can't parse entities", Failure::Parse),
    (400, "message text is empty", Failure::Empty),
    (403, "bot was blocked by the user", Failure::Blocked),
];

#[derive(Deserialize)]
struct Envelope<T> {
    ok: bool,
    result: Option<T>,
    error_code: Option<u16>,
    description: Option<String>,
    parameters: Option<Parameters>,
}

#[derive(Deserialize)]
struct Parameters {
    retry_after: Option<u64>,
}

#[derive(Deserialize)]
struct Sent {
    message_id: i64,
}

// Each URL carries the token, so none is ever logged, reported or printed.
struct Endpoints {
    send_message: Url,
    edit_message_text: Url,
    delete_webhook: Url,
    get_updates: Url,
    answer_callback_query: Url,
}

// Messages wait their turn a second apart; a hold longer than LONGEST_WAIT is refused at once, so the sender's backoff owns it.
struct Pace {
    next: Mutex<Instant>,
}

impl Pace {
    async fn turn(&self) -> Result<(), Failure> {
        loop {
            let due = {
                let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
                let now = Instant::now();
                if *next <= now {
                    *next = now + MESSAGE_INTERVAL;
                    return Ok(());
                }
                if *next - now > LONGEST_WAIT {
                    return Err(Failure::Status(429));
                }
                *next
            };
            sleep_until(due).await;
        }
    }

    fn hold(&self, wait: Duration) {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        *next = (*next).max(Instant::now() + wait);
    }
}

pub struct Telegram {
    http: Client,
    endpoints: Endpoints,
    chat: ChatId,
    chat_digest: ChatDigest,
    owner: UserId,
    pace: Pace,
    webhook_deleted: AtomicBool,
}

impl Telegram {
    pub const API: &str = "https://api.telegram.org";
    // The longest a send or an edit takes: its turn's wait, then one request.
    pub const LONGEST_CALL: Duration = LONGEST_WAIT.saturating_add(REQUEST_TIMEOUT);
    // The longest a poll takes: deleting a webhook, the long poll, and answering what it brought.
    pub const POLL_DEADLINE: Duration =
        POLL_TIMEOUT.saturating_add(REQUEST_TIMEOUT.saturating_mul(3));

    pub fn new(
        api: &str,
        token: BotToken,
        chat: ChatId,
        owner: UserId,
    ) -> Result<Self, SetupFailure> {
        let BotToken(token) = token;
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'_' | b'-');
        if token.is_empty() || !token.bytes().all(plain) {
            return Err(SetupFailure::Token);
        }
        let api = Url::parse(api).map_err(|_| SetupFailure::ApiUrl)?;
        if !matches!(api.scheme(), "http" | "https")
            || api.query().is_some()
            || api.fragment().is_some()
        {
            return Err(SetupFailure::ApiUrl);
        }
        let mut digest =
            Hmac::<Sha256>::new_from_slice(token.as_bytes()).map_err(|_| SetupFailure::Token)?;
        digest.update(chat.0.to_string().as_bytes());
        let chat_digest = ChatDigest(digest.finalize().into_bytes().into());
        let bot = format!("{}/bot{token}/", api.as_str().trim_end_matches('/'));
        let endpoint =
            |method: &str| Url::parse(&format!("{bot}{method}")).map_err(|_| SetupFailure::ApiUrl);
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .referer(false)
            .connect_timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| SetupFailure::Tls)?;
        Ok(Self {
            http,
            endpoints: Endpoints {
                send_message: endpoint("sendMessage")?,
                edit_message_text: endpoint("editMessageText")?,
                delete_webhook: endpoint("deleteWebhook")?,
                get_updates: endpoint("getUpdates")?,
                answer_callback_query: endpoint("answerCallbackQuery")?,
            },
            chat,
            chat_digest,
            owner,
            pace: Pace {
                next: Mutex::new(Instant::now()),
            },
            webhook_deleted: AtomicBool::new(false),
        })
    }

    // The chat as the service keeps it: HMAC-SHA256 keyed by the token over the chat's id in decimal (§8).
    pub fn chat_digest(&self) -> ChatDigest {
        self.chat_digest
    }

    // The caller writes the line of each send and edit, since only it knows the alert and the message's kind.
    pub async fn send(&self, message: &Message, sound: Sound) -> Result<MessageId, Failure> {
        let body = message.body(self.chat).map(|mut body| {
            body["disable_notification"] = json!(sound == Sound::Off);
            body
        });
        self.deliver::<Sent>(&self.endpoints.send_message, body)
            .await
            .map(|sent| MessageId(sent.message_id))
            .map_err(Refusal::failure)
    }

    pub async fn edit(&self, id: MessageId, message: &Message) -> Result<Edit, Failure> {
        let body = message.body(self.chat).map(|mut body| {
            body["message_id"] = json!(id.0);
            body
        });
        match self
            .deliver::<IgnoredAny>(&self.endpoints.edit_message_text, body)
            .await
        {
            Ok(_) => Ok(Edit::Edited),
            Err(Refusal::Unchanged) => Ok(Edit::Unchanged),
            Err(refusal) => Err(refusal.failure()),
        }
    }

    // A webhook set on the bot stops polling (§8): it is deleted before the first poll and again after a 409.
    pub async fn poll(&self, offset: Offset) -> Result<Updates, Failure> {
        let started = Instant::now();
        let deadline = started + Self::POLL_DEADLINE;
        let fetched: Result<Vec<Update>, (&str, Refusal)> = async {
            if !self.webhook_deleted.load(Ordering::Acquire) {
                self.call::<IgnoredAny>(&self.endpoints.delete_webhook, json!({}), REQUEST_TIMEOUT)
                    .await
                    .map_err(|refusal| ("delete_webhook", refusal))?;
                self.webhook_deleted.store(true, Ordering::Release);
            }
            let body = json!({
                "offset": offset.0,
                "timeout": POLL_TIMEOUT.as_secs(),
                "allowed_updates": ["callback_query"],
            });
            self.call(
                &self.endpoints.get_updates,
                body,
                POLL_TIMEOUT + REQUEST_TIMEOUT,
            )
            .await
            .map_err(|refusal| ("get_updates", refusal))
        }
        .await;
        let batch = match fetched {
            Ok(batch) => batch,
            Err((step, refusal)) => {
                if refusal.failure() == Failure::Status(409) {
                    self.webhook_deleted.store(false, Ordering::Release);
                }
                tracing::warn!(
                    operation = "telegram.poll",
                    product = "analytics",
                    door = "telegram",
                    step,
                    outcome = "failed",
                    cause = refusal.failure().to_string(),
                    retry_after_s = refusal.retry_after_s(),
                    duration_ms = started.elapsed().as_millis() as u64,
                    "failed"
                );
                return Err(refusal.failure());
            }
        };
        let mut updates = Updates {
            acknowledgements: Vec::new(),
            ignored: Vec::new(),
            next: offset.after(&batch),
        };
        for update in batch {
            let started = Instant::now();
            let callback = match update.judge(self.chat, self.owner) {
                Ok(callback) => callback,
                Err(reason) => {
                    tracing::info!(
                        operation = "telegram.update",
                        product = "analytics",
                        door = "telegram",
                        outcome = "ignored",
                        reason = reason.label(),
                        duration_ms = started.elapsed().as_millis() as u64,
                        "ignored"
                    );
                    updates.ignored.push(reason);
                    continue;
                }
            };
            // Answers share what is left of the poll's deadline; an acknowledgement unanswered still counts.
            let left = deadline
                .saturating_duration_since(Instant::now())
                .min(REQUEST_TIMEOUT);
            let answered = match left.is_zero() {
                true => Err(Refusal::Failed(Failure::Timeout)),
                false => {
                    self.call::<IgnoredAny>(
                        &self.endpoints.answer_callback_query,
                        json!({"callback_query_id": callback.query}),
                        left,
                    )
                    .await
                }
            };
            let duration_ms = started.elapsed().as_millis() as u64;
            match answered {
                Ok(_) => tracing::info!(
                    operation = "telegram.update",
                    product = "analytics",
                    door = "telegram",
                    outcome = "accepted",
                    answer = "answered",
                    duration_ms,
                    "accepted"
                ),
                Err(refusal) => tracing::warn!(
                    operation = "telegram.update",
                    product = "analytics",
                    door = "telegram",
                    outcome = "accepted",
                    answer = refusal.failure().to_string(),
                    retry_after_s = refusal.retry_after_s(),
                    duration_ms,
                    "accepted"
                ),
            }
            updates.acknowledgements.push(callback.acknowledgement);
        }
        Ok(updates)
    }

    // A message without visible text has no body and is refused as empty without a request.
    async fn deliver<T: DeserializeOwned>(
        &self,
        endpoint: &Url,
        body: Option<Value>,
    ) -> Result<T, Refusal> {
        let body = body.ok_or(Refusal::Failed(Failure::Empty))?;
        self.pace.turn().await.map_err(Refusal::Failed)?;
        self.call(endpoint, body, REQUEST_TIMEOUT).await
    }

    async fn call<T: DeserializeOwned>(
        &self,
        endpoint: &Url,
        body: Value,
        timeout: Duration,
    ) -> Result<T, Refusal> {
        let response = self
            .http
            .post(endpoint.clone())
            .timeout(timeout)
            .json(&body)
            .send()
            .await
            .map_err(|error| Refusal::Failed(Failure::transport(error)))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|error| Refusal::Failed(Failure::transport(error)))?;
        let Ok(envelope) = serde_json::from_slice::<Envelope<T>>(&bytes) else {
            if status.is_success() {
                return Err(Refusal::Failed(Failure::Decode));
            }
            return Err(Refusal::Failed(Failure::Status(status.as_u16())));
        };
        let retry_after_s = envelope
            .parameters
            .and_then(|parameters| parameters.retry_after)
            .map(|seconds| seconds.min(LONGEST_RETRY_AFTER_S));
        if let Some(seconds) = retry_after_s {
            self.pace.hold(Duration::from_secs(seconds));
        }
        if envelope.ok {
            return envelope.result.ok_or(Refusal::Failed(Failure::Decode));
        }
        let code = envelope.error_code.unwrap_or(status.as_u16());
        if let (429, Some(seconds)) = (code, retry_after_s) {
            return Err(Refusal::Limited(seconds));
        }
        let description = envelope.description.unwrap_or_default();
        if code == 400 && description.contains("message is not modified") {
            return Err(Refusal::Unchanged);
        }
        let described = DESCRIBED
            .iter()
            .find(|(known, phrase, _)| *known == code && description.contains(phrase));
        let failure = described.map_or(Failure::Status(code), |(_, _, failure)| *failure);
        Err(Refusal::Failed(failure))
    }
}
