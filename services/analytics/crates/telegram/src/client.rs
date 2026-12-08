use std::fmt;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use reqwest::{Client, Url};
use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use tokio::time::{Instant, sleep_until};

use crate::updates::{Offset, Update, Updates};
use crate::{ChatId, Message, MessageId, UserId};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_TIMEOUT: Duration = Duration::from_secs(50);
const MESSAGE_INTERVAL: Duration = Duration::from_secs(1);
const LONGEST_RETRY_AFTER: Duration = Duration::from_secs(3600);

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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Timeout,
    Connect,
    Status(u16),
    Decode,
}

impl Failure {
    fn transport(error: reqwest::Error) -> Self {
        let error = error.without_url();
        if error.is_timeout() {
            return Self::Timeout;
        }
        if error.is_body() || error.is_decode() {
            return Self::Decode;
        }
        Self::Connect
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => formatter.write_str("timeout"),
            Self::Connect => formatter.write_str("connect"),
            Self::Status(code) => write!(formatter, "status_{code}"),
            Self::Decode => formatter.write_str("decode"),
        }
    }
}

impl std::error::Error for Failure {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidConfiguration;

impl fmt::Display for InvalidConfiguration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid_configuration")
    }
}

impl std::error::Error for InvalidConfiguration {}

enum Refusal {
    Failed(Failure),
    Unchanged,
}

impl Refusal {
    fn into_failure(self) -> Failure {
        match self {
            Self::Failed(failure) => failure,
            Self::Unchanged => Failure::Status(400),
        }
    }
}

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

struct Pace {
    next: Mutex<Instant>,
}

impl Pace {
    async fn turn(&self) {
        loop {
            let due = {
                let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
                let now = Instant::now();
                if *next <= now {
                    *next = now + MESSAGE_INTERVAL;
                    return;
                }
                *next
            };
            sleep_until(due).await;
        }
    }

    fn hold(&self, wait: Duration) {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        *next = (*next).max(Instant::now() + wait.min(LONGEST_RETRY_AFTER));
    }
}

pub struct Telegram {
    http: Client,
    endpoints: Endpoints,
    chat: ChatId,
    owner: UserId,
    pace: Pace,
    webhook_deleted: OnceCell<()>,
}

impl Telegram {
    pub const API: &str = "https://api.telegram.org";

    pub fn new(
        api: &str,
        token: BotToken,
        chat: ChatId,
        owner: UserId,
    ) -> Result<Self, InvalidConfiguration> {
        let api = Url::parse(api).map_err(|_| InvalidConfiguration)?;
        let BotToken(token) = token;
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'_' | b'-');
        if !matches!(api.scheme(), "http" | "https")
            || api.query().is_some()
            || api.fragment().is_some()
            || token.is_empty()
            || !token.bytes().all(plain)
        {
            return Err(InvalidConfiguration);
        }
        let bot = format!("{}/bot{token}/", api.as_str().trim_end_matches('/'));
        let endpoint =
            |method: &str| Url::parse(&format!("{bot}{method}")).map_err(|_| InvalidConfiguration);
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .referer(false)
            .connect_timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| InvalidConfiguration)?;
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
            owner,
            pace: Pace {
                next: Mutex::new(Instant::now()),
            },
            webhook_deleted: OnceCell::new(),
        })
    }

    pub async fn send(&self, message: &Message, sound: Sound) -> Result<MessageId, Failure> {
        self.pace.turn().await;
        let started = Instant::now();
        let mut body = message.body(self.chat);
        body["disable_notification"] = json!(sound == Sound::Off);
        let sent = self
            .call::<Sent>(&self.endpoints.send_message, body, REQUEST_TIMEOUT)
            .await
            .map_err(Refusal::into_failure);
        let duration_ms = started.elapsed().as_millis() as u64;
        let loud = sound == Sound::On;
        match sent {
            Ok(sent) => {
                tracing::info!(
                    operation = "sink.send",
                    product = "analytics",
                    loud,
                    outcome = "sent",
                    duration_ms,
                    "sent"
                );
                Ok(MessageId(sent.message_id))
            }
            Err(failure) => {
                tracing::warn!(
                    operation = "sink.send",
                    product = "analytics",
                    loud,
                    outcome = "failed",
                    cause = failure.to_string(),
                    duration_ms,
                    "failed"
                );
                Err(failure)
            }
        }
    }

    pub async fn edit(&self, id: MessageId, message: &Message) -> Result<(), Failure> {
        self.pace.turn().await;
        let started = Instant::now();
        let mut body = message.body(self.chat);
        body["message_id"] = json!(id.0);
        let edited = self
            .call::<IgnoredAny>(&self.endpoints.edit_message_text, body, REQUEST_TIMEOUT)
            .await;
        let duration_ms = started.elapsed().as_millis() as u64;
        let outcome = match edited {
            Ok(_) => "edited",
            Err(Refusal::Unchanged) => "unchanged",
            Err(Refusal::Failed(failure)) => {
                tracing::warn!(
                    operation = "sink.edit",
                    product = "analytics",
                    outcome = "failed",
                    cause = failure.to_string(),
                    duration_ms,
                    "failed"
                );
                return Err(failure);
            }
        };
        tracing::info!(
            operation = "sink.edit",
            product = "analytics",
            outcome,
            duration_ms,
            "edited"
        );
        Ok(())
    }

    // The first poll deletes any webhook, since a webhook set on the bot stops polling (§8).
    pub async fn poll(&self, offset: Offset) -> Result<Updates, Failure> {
        self.webhook_deleted
            .get_or_try_init(|| async {
                self.call::<IgnoredAny>(&self.endpoints.delete_webhook, json!({}), REQUEST_TIMEOUT)
                    .await
                    .map(|_| ())
                    .map_err(Refusal::into_failure)
            })
            .await?;
        let body = json!({
            "offset": offset.0,
            "timeout": POLL_TIMEOUT.as_secs(),
            "allowed_updates": ["callback_query"],
        });
        let batch = self
            .call::<Vec<Update>>(
                &self.endpoints.get_updates,
                body,
                POLL_TIMEOUT + REQUEST_TIMEOUT,
            )
            .await
            .map_err(Refusal::into_failure)?;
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
            let answered = self
                .call::<IgnoredAny>(
                    &self.endpoints.answer_callback_query,
                    json!({"callback_query_id": callback.query}),
                    REQUEST_TIMEOUT,
                )
                .await;
            let duration_ms = started.elapsed().as_millis() as u64;
            match answered.map_err(Refusal::into_failure) {
                Ok(_) => tracing::info!(
                    operation = "telegram.update",
                    product = "analytics",
                    door = "telegram",
                    outcome = "accepted",
                    answer = "answered",
                    duration_ms,
                    "accepted"
                ),
                Err(failure) => tracing::warn!(
                    operation = "telegram.update",
                    product = "analytics",
                    door = "telegram",
                    outcome = "accepted",
                    answer = failure.to_string(),
                    duration_ms,
                    "accepted"
                ),
            }
            updates.acknowledgements.push(callback.acknowledgement);
        }
        Ok(updates)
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
        if let Some(seconds) = envelope
            .parameters
            .and_then(|parameters| parameters.retry_after)
        {
            self.pace.hold(Duration::from_secs(seconds));
        }
        if envelope.ok {
            return envelope.result.ok_or(Refusal::Failed(Failure::Decode));
        }
        let code = envelope.error_code.unwrap_or(status.as_u16());
        if code == 400
            && envelope
                .description
                .is_some_and(|description| description.contains("message is not modified"))
        {
            return Err(Refusal::Unchanged);
        }
        Err(Refusal::Failed(Failure::Status(code)))
    }
}
