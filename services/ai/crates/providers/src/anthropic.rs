use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, AeadInPlace, KeyInit, OsRng, rand_core::RngCore},
};
use futures_util::StreamExt;
use reqwest::{
    Client, Url,
    header::{HeaderMap, HeaderValue},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{sync::Semaphore, time::Instant};
use zeroize::Zeroize;

use crate::{
    AnswerBound, AssistantMessage, Certainty, Effort, FailureCode, FailureKind, JsonShape,
    MAX_PROVIDER_FRAME, MAX_REFUSAL_BODY, MAX_TEXT_BODY, Message, Part, ProviderFailure, Secret,
    Stop, StreamFault, TextEvent, TextOutcome, TextRequest, ToolCall, ToolFault, Usage,
    ValidationError, request_id,
};

pub struct CarryKey([u8; 32]);

impl CarryKey {
    pub fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    fn seal(&self, content: &[Value]) -> Result<String, ProviderFailure> {
        let mut nonce = [0u8; 24];
        OsRng
            .try_fill_bytes(&mut nonce)
            .map_err(|_| ProviderFailure::configuration())?;
        let mut sealed = nonce.to_vec();
        serde_json::to_writer(&mut sealed, content).map_err(|_| ProviderFailure::protocol())?;
        let cipher = XChaCha20Poly1305::new((&self.0).into());
        let tag = cipher
            .encrypt_in_place_detached(
                XNonce::from_slice(&nonce),
                b"windmill-ai-carry.v1",
                &mut sealed[nonce.len()..],
            )
            .map_err(|_| ProviderFailure::protocol())?;
        sealed.extend_from_slice(&tag);
        let prefix = "wm-carry.v1.";
        let mut carry = String::with_capacity(
            prefix.len() + base64::encoded_len(sealed.len(), false).unwrap_or_default(),
        );
        carry.push_str(prefix);
        URL_SAFE_NO_PAD.encode_string(&sealed, &mut carry);
        Ok(carry)
    }

    fn open(&self, carry: &str) -> Option<Vec<Value>> {
        if carry.len() > MAX_TEXT_BODY {
            return None;
        }
        let sealed = URL_SAFE_NO_PAD
            .decode(carry.strip_prefix("wm-carry.v1.")?)
            .ok()?;
        if sealed.len() < 40 {
            return None;
        }
        let cipher = XChaCha20Poly1305::new((&self.0).into());
        let mut bytes = cipher
            .decrypt(
                XNonce::from_slice(&sealed[..24]),
                chacha20poly1305::aead::Payload {
                    msg: &sealed[24..],
                    aad: b"windmill-ai-carry.v1",
                },
            )
            .ok()?;
        let content = serde_json::from_slice(&bytes).ok();
        bytes.zeroize();
        content
    }
}

impl Drop for CarryKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reasoning {
    Adaptive,
    Budget,
    Disabled,
}

pub struct ModelProfile {
    pub model: String,
    pub reasoning: Reasoning,
    pub max_effort: Effort,
    pub image_token_ceiling: u64,
    pub tool_overhead_tokens: u64,
}

pub struct PreparedText {
    body: Value,
    fallback_input: u64,
    cache: bool,
    max_tokens: u32,
    min_tokens: u32,
    model: String,
}

impl PreparedText {
    pub fn cache(&self) -> bool {
        self.cache
    }
    pub fn model(&self) -> &str {
        &self.model
    }
    pub fn max_tokens(&self) -> u32 {
        self.max_tokens
    }
    pub fn min_tokens(&self) -> u32 {
        self.min_tokens
    }
}

const COUNT_DEADLINE: Duration = Duration::from_secs(2);
const COUNT_PACE: Duration = Duration::from_micros(12_500);
const COUNT_ROOM: Duration = Duration::from_millis(500);
const COUNT_HOLD_MAX: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CountSource {
    Provider,
    Retried,
    Fallback(CountFallback),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CountFallback {
    RateLimited,
    Paced,
    Deadline,
    Unavailable,
}

impl CountSource {
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Provider => None,
            Self::Retried => Some("retried"),
            Self::Fallback(CountFallback::RateLimited) => Some("rate_limited"),
            Self::Fallback(CountFallback::Paced) => Some("paced"),
            Self::Fallback(CountFallback::Deadline) => Some("deadline"),
            Self::Fallback(CountFallback::Unavailable) => Some("unavailable"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputCount {
    pub input_tokens: u64,
    pub source: CountSource,
}

struct CountDoor {
    turn: Semaphore,
    line: Mutex<CountLine>,
}

struct CountLine {
    next: Instant,
    closed_until: Instant,
    waiting: HashSet<String>,
}

struct CountPlace<'door> {
    door: &'door CountDoor,
    principal: String,
}

impl CountLine {
    fn refusal(&self, deadline: Instant) -> CountFallback {
        if self.closed_until + COUNT_ROOM > deadline {
            return CountFallback::RateLimited;
        }
        CountFallback::Paced
    }
}

impl CountDoor {
    fn new(now: Instant) -> Self {
        Self {
            turn: Semaphore::new(1),
            line: Mutex::new(CountLine {
                next: now,
                closed_until: now,
                waiting: HashSet::new(),
            }),
        }
    }

    fn line(&self) -> MutexGuard<'_, CountLine> {
        self.line.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn enter(
        &self,
        principal: &str,
        now: Instant,
        deadline: Instant,
    ) -> Result<CountPlace<'_>, CountFallback> {
        let mut line = self.line();
        let turn =
            now.max(line.next).max(line.closed_until) + COUNT_PACE * line.waiting.len() as u32;
        if turn + COUNT_ROOM > deadline {
            return Err(line.refusal(deadline));
        }
        if !line.waiting.insert(principal.to_owned()) {
            return Err(CountFallback::Paced);
        }
        Ok(CountPlace {
            door: self,
            principal: principal.to_owned(),
        })
    }

    fn close(&self, until: Instant) {
        let mut line = self.line();
        line.closed_until = line.closed_until.max(until);
    }
}

impl CountPlace<'_> {
    async fn turn(self, deadline: Instant) -> Result<(), CountFallback> {
        let last_start = deadline - COUNT_ROOM;
        let Ok(Ok(_turn)) = tokio::time::timeout_at(last_start, self.door.turn.acquire()).await
        else {
            return Err(self.door.line().refusal(deadline));
        };
        loop {
            let opens = {
                let mut line = self.door.line();
                if line.closed_until > last_start {
                    return Err(CountFallback::RateLimited);
                }
                let opens = line.next.max(line.closed_until);
                let now = Instant::now();
                if opens <= now {
                    line.next = now.max(opens + COUNT_PACE);
                    return Ok(());
                }
                opens
            };
            tokio::time::sleep_until(opens).await;
        }
    }
}

impl Drop for CountPlace<'_> {
    fn drop(&mut self) {
        self.door.line().waiting.remove(&self.principal);
    }
}

pub struct Anthropic {
    client: Client,
    messages_url: Url,
    count_url: Url,
    count_door: CountDoor,
    carry_key: CarryKey,
}

impl Anthropic {
    pub fn new(
        base_url: &str,
        api_key: Secret,
        carry_key: CarryKey,
    ) -> Result<Self, ProviderFailure> {
        let url = Url::parse(base_url).map_err(|_| ProviderFailure::configuration())?;
        if !matches!(url.scheme(), "https" | "http")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(ProviderFailure::configuration());
        }
        let mut headers = HeaderMap::new();
        let mut key = HeaderValue::from_str(api_key.expose())
            .map_err(|_| ProviderFailure::configuration())?;
        key.set_sensitive(true);
        headers.insert("x-api-key", key);
        headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
        let client = Client::builder()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .referer(false)
            .connection_verbose(false)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|_| ProviderFailure::configuration())?;
        let base = format!("{}/", url.as_str().trim_end_matches('/'));
        let base = Url::parse(&base).map_err(|_| ProviderFailure::configuration())?;
        Ok(Self {
            client,
            messages_url: base
                .join("v1/messages")
                .map_err(|_| ProviderFailure::configuration())?,
            count_url: base
                .join("v1/messages/count_tokens")
                .map_err(|_| ProviderFailure::configuration())?,
            count_door: CountDoor::new(Instant::now()),
            carry_key,
        })
    }

    pub fn prepare(
        &self,
        request: TextRequest,
        profile: &ModelProfile,
    ) -> Result<PreparedText, ValidationError> {
        request.validate()?;
        if profile.model.is_empty()
            || profile.image_token_ceiling == 0
            || profile.tool_overhead_tokens == 0
        {
            return Err(ValidationError::InvalidRequest);
        }
        let mut tools: Vec<Value> = request
            .tools
            .into_iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.input,
                    "strict": tool.strict,
                })
            })
            .collect();
        let mut system: Vec<Value> = request
            .system
            .into_iter()
            .map(|text| json!({"type":"text","text":text}))
            .collect();
        let mut messages = Vec::new();
        let mut image_count = 0u64;
        let mut image_data_bytes = 0u64;
        for message in request.messages {
            let (role, content) = match message {
                Message::Tool { results } => {
                    let content = results
                        .into_iter()
                        .map(|result| {
                            json!({
                                "type": "tool_result",
                                "tool_use_id": result.id,
                                "content": result.content,
                                "is_error": result.is_error,
                            })
                        })
                        .collect();
                    ("user", content)
                }
                Message::User { parts } => {
                    let mut content = Vec::new();
                    for part in parts {
                        match part {
                            Part::Text { text } => content.push(json!({"type":"text","text":text})),
                            Part::Image { image } => {
                                image_count += 1;
                                image_data_bytes += image.data.len() as u64;
                                content.push(json!({
                                    "type": "image",
                                    "source": {"type":"base64", "media_type":image.media_type, "data":image.data},
                                }));
                            }
                            Part::ToolCall { .. } | Part::Picture { .. } => {
                                return Err(ValidationError::InvalidRequest);
                            }
                        }
                    }
                    ("user", content)
                }
                Message::Assistant { parts, carry } => {
                    let content = match carry
                        .as_deref()
                        .and_then(|carry| self.carry_key.open(carry))
                    {
                        Some(content) => content,
                        None => {
                            let mut content = Vec::new();
                            for part in parts {
                                match part {
                                    Part::Text { text } => {
                                        content.push(json!({"type":"text", "text":text}))
                                    }
                                    Part::ToolCall { tool_call } => content.push(json!({
                                        "type":"tool_use", "id":tool_call.id,
                                        "name":tool_call.name, "input":tool_call.input,
                                    })),
                                    Part::Image { .. } | Part::Picture { .. } => {
                                        return Err(ValidationError::InvalidRequest);
                                    }
                                }
                            }
                            content
                        }
                    };
                    ("assistant", content)
                }
            };
            messages.push(json!({"role":role,"content":content}));
        }
        if request.cache {
            if let Some(last) = system.last_mut() {
                last["cache_control"] = json!({"type":"ephemeral","ttl":"5m"});
            } else if let Some(last) = tools.last_mut() {
                last["cache_control"] = json!({"type":"ephemeral","ttl":"5m"});
            }
            if let Some(last) = messages
                .last_mut()
                .and_then(|message| message["content"].as_array_mut())
                .and_then(|content| {
                    content.iter_mut().rev().find(|block| {
                        matches!(
                            block["type"].as_str(),
                            Some("text" | "image" | "tool_use" | "tool_result")
                        )
                    })
                })
            {
                last["cache_control"] = json!({"type":"ephemeral","ttl":"5m"});
            }
        }
        let tool_overhead = if tools.is_empty() {
            0
        } else {
            profile.tool_overhead_tokens
        };
        let mut body = json!({
            "model": profile.model,
            "system": system,
            "messages": messages,
            "tools": tools,
            "max_tokens": request.output.max_tokens,
            "stream": true,
        });
        if profile.reasoning == Reasoning::Adaptive {
            body["thinking"] = json!({"type":"adaptive"});
            body["output_config"] = json!({"effort":request.effort.min(profile.max_effort)});
        }
        if profile.reasoning == Reasoning::Budget
            && request
                .output
                .min_tokens
                .unwrap_or(request.output.max_tokens)
                > 1024
        {
            body["thinking"] = json!({"type":"enabled","budget_tokens":1024});
        }
        if let Some(schema) = request.output.schema {
            body["output_config"]["format"] = json!({"type":"json_schema","schema":schema});
        }
        let mut size = RequestSize(0);
        serde_json::to_writer(&mut size, &body).map_err(|_| ValidationError::TooLarge)?;
        let input = (size.0 as u64)
            .checked_sub(image_data_bytes)
            .and_then(|text| {
                text.checked_add(image_count.checked_mul(profile.image_token_ceiling)?)
            })
            .and_then(|sum| sum.checked_add(tool_overhead))
            .ok_or(ValidationError::InvalidRequest)?;
        Ok(PreparedText {
            body,
            fallback_input: input,
            cache: request.cache,
            max_tokens: request.output.max_tokens,
            min_tokens: request
                .output
                .min_tokens
                .unwrap_or(request.output.max_tokens),
            model: profile.model.clone(),
        })
    }

    pub async fn count(
        &self,
        prepared: &PreparedText,
        principal: &str,
    ) -> Result<InputCount, ProviderFailure> {
        let deadline = Instant::now() + COUNT_DEADLINE;
        let fallback = |reason| {
            Ok(InputCount {
                input_tokens: prepared.fallback_input,
                source: CountSource::Fallback(reason),
            })
        };
        let mut body = prepared.body.clone();
        let Some(object) = body.as_object_mut() else {
            return fallback(CountFallback::Unavailable);
        };
        object.remove("stream");
        object.remove("max_tokens");
        for attempt in [CountSource::Provider, CountSource::Retried] {
            let place = match self.count_door.enter(principal, Instant::now(), deadline) {
                Ok(place) => place,
                Err(reason) => return fallback(reason),
            };
            if let Err(reason) = place.turn(deadline).await {
                return fallback(reason);
            }
            let asked = async {
                let response = self
                    .client
                    .post(self.count_url.clone())
                    .json(&body)
                    .send()
                    .await
                    .map_err(|_| {
                        let failure = ProviderFailure::new(
                            FailureCode::ProviderUnavailable,
                            Certainty::Unconsumed,
                            FailureKind::Transport,
                        );
                        (failure, None)
                    })?;
                let status = response.status().as_u16();
                let id = request_id(
                    response
                        .headers()
                        .get("request-id")
                        .and_then(|value| value.to_str().ok()),
                );
                if !response.status().is_success() {
                    let retry_after = response
                        .headers()
                        .get("retry-after")
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.trim().parse::<u64>().ok())
                        .map(|seconds| Duration::from_secs(seconds).min(COUNT_HOLD_MAX));
                    return Err((refused(status, id, response).await, retry_after));
                }
                let mut bytes = Vec::new();
                let mut stream = response.bytes_stream();
                while let Some(chunk) = stream.next().await {
                    let chunk = chunk.map_err(|_| (ProviderFailure::protocol(), None))?;
                    if bytes.len() + chunk.len() > MAX_PROVIDER_FRAME {
                        return Err((ProviderFailure::protocol(), None));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                let value: Value = serde_json::from_slice(&bytes)
                    .map_err(|_| (ProviderFailure::protocol(), None))?;
                value["input_tokens"]
                    .as_u64()
                    .ok_or((ProviderFailure::protocol(), None))
            };
            match tokio::time::timeout_at(deadline, asked).await {
                Ok(Ok(input_tokens)) => {
                    return Ok(InputCount {
                        input_tokens,
                        source: attempt,
                    });
                }
                Ok(Err((failure, _)))
                    if failure.code == FailureCode::ProviderRejected
                        || failure.key_account_fault =>
                {
                    return Err(failure);
                }
                Ok(Err((failure, Some(wait)))) if failure.http_status == Some(429) => {
                    self.count_door.close(Instant::now() + wait)
                }
                Ok(Err((failure, None))) if failure.http_status == Some(429) => {
                    return fallback(CountFallback::RateLimited);
                }
                Ok(Err(_)) => return fallback(CountFallback::Unavailable),
                Err(_) => return fallback(CountFallback::Deadline),
            }
        }
        fallback(CountFallback::RateLimited)
    }

    pub async fn run<F: FnMut(TextEvent<'_>) + Send>(
        &self,
        mut prepared: PreparedText,
        max_tokens: u32,
        mut emit: F,
    ) -> TextOutcome {
        if max_tokens == 0 || max_tokens > prepared.max_tokens || max_tokens < prepared.min_tokens {
            return TextOutcome::failed(ProviderFailure::new(
                FailureCode::ProviderRejected,
                Certainty::Unconsumed,
                FailureKind::Configuration,
            ));
        }
        prepared.body["max_tokens"] = json!(max_tokens);
        let bound = AnswerBound::new(max_tokens);
        let response = self
            .client
            .post(self.messages_url.clone())
            .json(&prepared.body)
            .send();
        drop(prepared);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
        let response = match tokio::time::timeout_at(deadline, response).await {
            Ok(Ok(response)) => response,
            Ok(Err(error)) => {
                let (code, certainty, kind) = if error.is_connect() || error.is_builder() {
                    (
                        FailureCode::ProviderUnavailable,
                        Certainty::Unconsumed,
                        FailureKind::Connect,
                    )
                } else if error.is_timeout() {
                    (
                        FailureCode::ProviderFailed,
                        Certainty::Assumed,
                        FailureKind::Timeout,
                    )
                } else {
                    (
                        FailureCode::ProviderFailed,
                        Certainty::Assumed,
                        FailureKind::Transport,
                    )
                };
                return TextOutcome::failed(ProviderFailure::new(code, certainty, kind));
            }
            Err(_) => {
                return TextOutcome::failed(ProviderFailure::new(
                    FailureCode::ProviderFailed,
                    Certainty::Assumed,
                    FailureKind::Timeout,
                ));
            }
        };
        let status = response.status().as_u16();
        let id = request_id(
            response
                .headers()
                .get("request-id")
                .and_then(|value| value.to_str().ok()),
        );
        if !response.status().is_success() {
            return TextOutcome::failed(refused(status, id, response).await);
        }
        let mut parser = EventStream::default();
        let mut message = AnthropicMessage::new(bound.content);
        let mut stream = response.bytes_stream();
        let mut total = 0usize;
        let mut failure = None;
        let result = async {
            while let Some(chunk) = stream.next().await {
                let chunk = match chunk {
                    Ok(chunk) => chunk,
                    Err(_) => {
                        return Err(failure.unwrap_or_else(|| {
                            message.first_failure(ProviderFailure::new(
                                FailureCode::ProviderFailed,
                                Certainty::Assumed,
                                FailureKind::Transport,
                            ))
                        }));
                    }
                };
                if failure.is_some() {
                    continue;
                }
                total = total.saturating_add(chunk.len());
                if total > bound.stream {
                    message.refuse(ProviderFailure::limit());
                }
                match parser.push(&chunk) {
                    Ok(frames) => {
                        for frame in frames {
                            let event = match frame {
                                Frame::Event(event) => event,
                                // The frame is skipped whole, so the stream after it still reads for its usage.
                                Frame::TooDeep { tool_input } => {
                                    message.refuse(if tool_input {
                                        ProviderFailure::tool(ToolFault::Depth)
                                    } else {
                                        ProviderFailure::protocol().at(StreamFault::Frame)
                                    });
                                    continue;
                                }
                            };
                            let read = StreamFault::reading(&event);
                            match message.accept(event, &mut emit) {
                                Ok(true) => return message.finish(&self.carry_key),
                                Ok(false) => {}
                                Err(error) if error.service_bound().is_some() => {
                                    message.refuse(error)
                                }
                                Err(error) => {
                                    failure = Some(message.first_failure(error.at(read)));
                                    break;
                                }
                            }
                        }
                    }
                    Err(error) => {
                        failure = Some(message.first_failure(error.at(StreamFault::Frame)))
                    }
                }
                if failure.is_some() {
                    parser = EventStream::default();
                    message = AnthropicMessage::new(bound.content);
                }
            }
            Err(failure.unwrap_or_else(|| {
                message.first_failure(ProviderFailure::protocol().at(StreamFault::CutOff))
            }))
        };
        let mut outcome = match tokio::time::timeout_at(deadline, result).await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(failure)) => TextOutcome::failed(failure),
            Err(_) => TextOutcome::failed(ProviderFailure::new(
                FailureCode::ProviderFailed,
                Certainty::Assumed,
                FailureKind::Timeout,
            )),
        };
        outcome.request_id = id.clone();
        outcome.http_status = Some(status);
        if let Some(failure) = &mut outcome.failure {
            failure.request_id = id;
            failure.http_status = Some(status);
        }
        outcome
    }
}

async fn refused(
    status: u16,
    request_id: Option<String>,
    response: reqwest::Response,
) -> ProviderFailure {
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    let read = async {
        while body.len() < MAX_REFUSAL_BODY
            && let Some(Ok(chunk)) = stream.next().await
        {
            body.extend_from_slice(&chunk[..chunk.len().min(MAX_REFUSAL_BODY - body.len())]);
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), read).await;
    let failure = ProviderFailure::status(status, request_id, &body);
    body.zeroize();
    failure
}

#[derive(Clone, Debug, PartialEq)]
enum Frame {
    Event(Value),
    // Not parsed; `tool_input` when it starts a `tool_use` block, the one frame a tool's input nests that deep in.
    TooDeep { tool_input: bool },
}

// All that is read of a frame too deep to parse: the type of the block it starts. Serde skips the rest without recursing.
#[derive(Deserialize)]
struct BlockStart {
    content_block: BlockType,
}

#[derive(Deserialize)]
struct BlockType {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Default)]
struct EventStream {
    bytes: Vec<u8>,
    scanned: usize,
}

impl EventStream {
    const SEPARATORS: [&[u8]; 2] = [b"\n\n", b"\r\n\r\n"];
    // A tool's input is the deepest thing a frame carries, two levels in: inside the event and its `content_block`.
    const MAX_DEPTH: usize = ToolCall::MAX_INPUT_DEPTH + 2;

    fn push(&mut self, chunk: &[u8]) -> Result<Vec<Frame>, ProviderFailure> {
        self.bytes.extend_from_slice(chunk);
        let mut frames = Vec::new();
        let mut start = 0;
        let mut from = self.scanned;
        loop {
            let separator = (from..self.bytes.len()).find_map(|index| {
                Self::SEPARATORS
                    .into_iter()
                    .find(|separator| self.bytes[index..].starts_with(separator))
                    .map(|separator| (index, separator.len()))
            });
            let Some((end, separator_length)) = separator else {
                break;
            };
            if end - start > MAX_PROVIDER_FRAME {
                return Err(ProviderFailure::protocol());
            }
            let frame = std::str::from_utf8(&self.bytes[start..end])
                .map_err(|_| ProviderFailure::protocol())?;
            let mut data = String::new();
            let mut name = None;
            for line in frame.lines() {
                if let Some(value) = line.strip_prefix("event:") {
                    name = Some(value.trim());
                }
                if let Some(value) = line.strip_prefix("data:") {
                    if !data.is_empty() {
                        data.push('\n');
                    }
                    data.push_str(value.strip_prefix(' ').unwrap_or(value));
                }
            }
            if JsonShape::of(data.as_bytes()).depth > Self::MAX_DEPTH {
                let tool_input = name == Some("content_block_start")
                    && serde_json::from_str::<BlockStart>(&data)
                        .is_ok_and(|start| start.content_block.kind == "tool_use");
                frames.push(Frame::TooDeep { tool_input });
            } else if !data.is_empty() {
                let value: Value =
                    serde_json::from_str(&data).map_err(|_| ProviderFailure::protocol())?;
                if let Some(name) = name
                    && value["type"].as_str() != Some(name)
                {
                    return Err(ProviderFailure::protocol());
                }
                frames.push(Frame::Event(value));
            }
            start = end + separator_length;
            from = start;
        }
        self.bytes.drain(..start);
        // A separator the next chunk completes can begin in the last three bytes, so they are scanned again.
        self.scanned = self.bytes.len().saturating_sub(b"\r\n\r\n".len() - 1);
        let begun_separator = Self::SEPARATORS
            .into_iter()
            .flat_map(|separator| (1..separator.len()).map(move |length| &separator[..length]))
            .filter(|begun| self.bytes.ends_with(begun))
            .map(<[u8]>::len)
            .max()
            .unwrap_or(0);
        if self.bytes.len() - begun_separator > MAX_PROVIDER_FRAME {
            return Err(ProviderFailure::protocol());
        }
        Ok(frames)
    }
}

struct Block {
    value: Value,
    json: String,
    complete: bool,
    invalid_tool: bool,
}

impl Block {
    fn is_whole(&self) -> bool {
        self.complete && !self.invalid_tool
    }

    // The provider leaves the block of a tool call it cut short open; every other block it closes.
    fn is_left_open(&self) -> bool {
        !self.complete && self.value["type"] != "tool_use"
    }
}

struct AnthropicMessage {
    started: bool,
    delta: bool,
    blocks: BTreeMap<u64, Block>,
    kept: usize,
    bound: usize,
    // Once set, nothing more of the answer is kept or passed on, and the rest of its stream is read for its usage.
    refused: Option<ProviderFailure>,
    usage: Option<Usage>,
    stop: Option<Stop>,
    unknown_stop: bool,
}

impl AnthropicMessage {
    fn new(bound: usize) -> Self {
        Self {
            started: false,
            delta: false,
            blocks: BTreeMap::new(),
            kept: 0,
            bound,
            refused: None,
            usage: None,
            stop: None,
            unknown_stop: false,
        }
    }

    fn refuse(&mut self, failure: ProviderFailure) {
        self.refused.get_or_insert(failure);
        self.blocks = BTreeMap::new();
    }

    fn first_failure(&self, failure: ProviderFailure) -> ProviderFailure {
        self.refused.clone().unwrap_or(failure)
    }

    fn keep(&mut self, bytes: usize) -> Result<(), ProviderFailure> {
        self.kept = self.kept.saturating_add(bytes);
        if self.kept > self.bound {
            return Err(ProviderFailure::limit());
        }
        Ok(())
    }

    fn accept(
        &mut self,
        mut value: Value,
        emit: &mut impl FnMut(TextEvent<'_>),
    ) -> Result<bool, ProviderFailure> {
        let kind = value["type"]
            .as_str()
            .ok_or_else(ProviderFailure::protocol)?;
        match kind {
            "content_block_start" | "content_block_delta" | "content_block_stop"
                if self.refused.is_some() => {}
            "ping" => {}
            "error" => {
                return Err(ProviderFailure::new(
                    FailureCode::ProviderFailed,
                    Certainty::Assumed,
                    FailureKind::ProviderError,
                ));
            }
            "message_start" => {
                if self.started
                    || value["message"]["role"] != "assistant"
                    || value["message"]["content"]
                        .as_array()
                        .is_none_or(|content| !content.is_empty())
                {
                    return Err(ProviderFailure::protocol());
                }
                self.started = true;
                self.usage = parse_usage(&value["message"]["usage"]);
            }
            "content_block_start" => {
                if !self.started || self.delta {
                    return Err(ProviderFailure::protocol());
                }
                let index = value["index"]
                    .as_u64()
                    .ok_or_else(ProviderFailure::protocol)?;
                if index != self.blocks.len() as u64
                    || self.blocks.values().any(|block| !block.complete)
                {
                    return Err(ProviderFailure::protocol());
                }
                let block = value["content_block"].take();
                match block["type"].as_str() {
                    Some("text") => {
                        let text = block["text"]
                            .as_str()
                            .ok_or_else(ProviderFailure::protocol)?;
                        if !text.is_empty() {
                            emit(TextEvent::Text {
                                delta: text.to_owned(),
                            });
                        }
                    }
                    Some("tool_use") => {
                        if block["id"].as_str().is_none()
                            || block["name"].as_str().is_none()
                            || !block["input"].is_object()
                        {
                            return Err(ProviderFailure::protocol());
                        }
                    }
                    Some("thinking") => {
                        if block["thinking"].as_str().is_none() {
                            return Err(ProviderFailure::protocol());
                        }
                    }
                    Some("redacted_thinking") => {
                        if block["data"].as_str().is_none() {
                            return Err(ProviderFailure::protocol());
                        }
                    }
                    _ => return Err(ProviderFailure::protocol()),
                }
                self.keep(
                    serde_json::to_vec(&block)
                        .map_err(|_| ProviderFailure::protocol())?
                        .len(),
                )?;
                self.blocks.insert(
                    index,
                    Block {
                        value: block,
                        json: String::new(),
                        complete: false,
                        invalid_tool: false,
                    },
                );
            }
            "content_block_delta" => {
                let index = value["index"]
                    .as_u64()
                    .ok_or_else(ProviderFailure::protocol)?;
                let (field, expected) = match value["delta"]["type"].as_str() {
                    Some("text_delta") => ("text", "text"),
                    Some("thinking_delta") => ("thinking", "thinking"),
                    Some("signature_delta") => ("signature", "thinking"),
                    Some("input_json_delta") => ("partial_json", "tool_use"),
                    _ => return Err(ProviderFailure::protocol()),
                };
                let Value::String(text) = value["delta"][field].take() else {
                    return Err(ProviderFailure::protocol());
                };
                self.keep(text.len())?;
                let block = self
                    .blocks
                    .get_mut(&index)
                    .filter(|block| !block.complete && block.value["type"] == expected)
                    .ok_or_else(ProviderFailure::protocol)?;
                if field == "partial_json" {
                    block.json.push_str(&text);
                } else if let Value::String(whole) = &mut block.value[field] {
                    whole.push_str(&text);
                } else {
                    block.value[field] = Value::String(text.clone());
                }
                if field == "text" {
                    emit(TextEvent::Text { delta: text });
                }
            }
            "content_block_stop" => {
                let index = value["index"]
                    .as_u64()
                    .ok_or_else(ProviderFailure::protocol)?;
                let shape = JsonShape::of(
                    self.blocks
                        .get(&index)
                        .filter(|block| !block.complete)
                        .ok_or_else(ProviderFailure::protocol)?
                        .json
                        .as_bytes(),
                );
                // A tool's input is held as the bytes that arrived and again as the values each opening makes of them.
                self.keep(
                    shape
                        .openings
                        .saturating_mul(2 * std::mem::size_of::<Value>()),
                )?;
                let block = self
                    .blocks
                    .get_mut(&index)
                    .ok_or_else(ProviderFailure::protocol)?;
                block.complete = true;
                if block.value["type"] == "tool_use" {
                    let fault = if shape.depth > ToolCall::MAX_INPUT_DEPTH {
                        Some(ToolFault::Depth)
                    } else {
                        ToolCall::fault(
                            block.value["id"]
                                .as_str()
                                .ok_or_else(ProviderFailure::protocol)?,
                            block.value["name"]
                                .as_str()
                                .ok_or_else(ProviderFailure::protocol)?,
                        )
                    };
                    if let Some(fault) = fault {
                        return Err(ProviderFailure::tool(fault));
                    }
                    let json = std::mem::take(&mut block.json);
                    if !json.is_empty() {
                        match serde_json::from_str::<Value>(&json) {
                            Ok(input) if input.is_object() => block.value["input"] = input,
                            _ => block.invalid_tool = true,
                        }
                    }
                    if !block.invalid_tool {
                        emit(TextEvent::ToolCall {
                            id: block.value["id"]
                                .as_str()
                                .ok_or_else(ProviderFailure::protocol)?,
                            name: block.value["name"]
                                .as_str()
                                .ok_or_else(ProviderFailure::protocol)?,
                            input: &block.value["input"],
                        });
                    }
                }
            }
            "message_delta" => {
                if !self.started || self.blocks.values().any(Block::is_left_open) {
                    return Err(ProviderFailure::protocol());
                }
                self.delta = true;
                if let Some(usage) = &mut self.usage {
                    if let Some(output) = value["usage"]["output_tokens"].as_u64() {
                        usage.output_tokens = output;
                    } else {
                        self.usage = None;
                    }
                }
                if let Some(reason) = value["delta"]["stop_reason"].as_str() {
                    self.stop = match reason {
                        "end_turn" => Some(Stop::Completed),
                        "tool_use" => Some(Stop::ToolCalls),
                        "max_tokens" => Some(Stop::Truncated),
                        "refusal" => Some(Stop::Declined),
                        _ => None,
                    };
                    self.unknown_stop = self.stop.is_none();
                }
            }
            "message_stop" => {
                if !self.started || !self.delta || (self.stop.is_none() && !self.unknown_stop) {
                    return Err(ProviderFailure::protocol());
                }
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }

    fn finish(self, key: &CarryKey) -> Result<TextOutcome, ProviderFailure> {
        if let Some(failure) = self.refused {
            return Ok(TextOutcome {
                usage: self.usage,
                message: None,
                stop: self.stop,
                failure: Some(failure),
                request_id: None,
                http_status: None,
            });
        }
        let has_unfinished_call = self.blocks.values().any(|block| !block.is_whole());
        let content: Vec<Value> = self
            .blocks
            .into_values()
            .filter(Block::is_whole)
            .map(|block| block.value)
            .collect();
        let carry = key.seal(&content)?;
        let owned = |value: Value| {
            serde_json::from_value::<String>(value).map_err(|_| ProviderFailure::protocol())
        };
        let mut parts = Vec::new();
        for mut block in content {
            match block["type"].as_str() {
                Some("text") => parts.push(Part::Text {
                    text: owned(block["text"].take())?,
                }),
                Some("tool_use") => parts.push(Part::ToolCall {
                    tool_call: ToolCall {
                        id: owned(block["id"].take())?,
                        name: owned(block["name"].take())?,
                        input: block["input"].take(),
                    },
                }),
                _ => {}
            }
        }
        let fault = if self.unknown_stop {
            Some(StreamFault::StopReason)
        } else if has_unfinished_call && !self.stop.is_some_and(Stop::is_early) {
            Some(StreamFault::UnfinishedCall)
        } else {
            None
        };
        Ok(TextOutcome {
            usage: self.usage,
            message: Some(AssistantMessage {
                role: "assistant",
                parts,
                carry,
            }),
            stop: self.stop,
            failure: fault.map(|fault| ProviderFailure::protocol().at(fault)),
            request_id: None,
            http_status: None,
        })
    }
}

fn parse_usage(value: &Value) -> Option<Usage> {
    let input_tokens = value["input_tokens"].as_u64()?;
    let cache_creation_input_tokens = value
        .get("cache_creation_input_tokens")
        .filter(|value| !value.is_null())
        .map(Value::as_u64)
        .unwrap_or(Some(0))?;
    let cache_read_input_tokens = value
        .get("cache_read_input_tokens")
        .filter(|value| !value.is_null())
        .map(Value::as_u64)
        .unwrap_or(Some(0))?;
    let (cache_creation_5m_input_tokens, cache_creation_1h_input_tokens) =
        if value["cache_creation"].is_object() {
            (
                value["cache_creation"]["ephemeral_5m_input_tokens"].as_u64()?,
                value["cache_creation"]["ephemeral_1h_input_tokens"].as_u64()?,
            )
        } else {
            (cache_creation_input_tokens, 0)
        };
    if cache_creation_5m_input_tokens.checked_add(cache_creation_1h_input_tokens)?
        != cache_creation_input_tokens
    {
        return None;
    }
    if value
        .get("server_tool_use")
        .and_then(Value::as_object)
        .is_some_and(|counts| counts.values().any(|count| count.as_u64() != Some(0)))
    {
        return None;
    }
    Some(Usage {
        input_tokens,
        cache_creation_input_tokens,
        cache_read_input_tokens,
        cache_creation_5m_input_tokens,
        cache_creation_1h_input_tokens,
        output_tokens: 0,
    })
}

struct RequestSize(usize);

impl std::io::Write for RequestSize {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len())
            .filter(|size| *size <= MAX_TEXT_BODY)
            .ok_or_else(|| std::io::Error::other("provider_request_too_large"))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/anthropic_stream.rs"]
mod tests;
