mod anthropic;
mod realtime;
mod text;

pub use anthropic::{
    Anthropic, CarryKey, CountFallback, CountSource, InputCount, ModelProfile, PreparedText,
    Reasoning,
};
pub use realtime::{LiveClient, LiveConfig, LiveEvent, LiveSession};
pub use text::{
    AssistantMessage, Effort, Image, Message, Output, Part, Picture, TextClass, TextRequest, Tool,
    ToolCall, ToolResult, ValidationError,
};

use serde::Serialize;
use zeroize::Zeroize;

pub const MAX_TEXT_BODY: usize = 8 * 1024 * 1024;
pub(crate) const MAX_JSON_DEPTH: usize = 64;
pub const MAX_AUDIO_FRAME: usize = 64 * 1024;
pub(crate) const MAX_PROVIDER_FRAME: usize = 1024 * 1024;
pub(crate) const MAX_PROVIDER_RESPONSE: usize = 16 * 1024 * 1024;
pub(crate) const ANSWER_BYTES_PER_TOKEN: usize = 256;
pub(crate) const ANSWER_BYTES_BASE: usize = 64 * 1024;
pub(crate) const ANSWER_CONTENT_BYTES_PER_TOKEN: usize = 32;
pub(crate) const ANSWER_CONTENT_BASE: usize = 16 * 1024;
pub(crate) const MAX_REFUSAL_BODY: usize = 16 * 1024;

pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    ProviderRejected,
    ProviderUnavailable,
    ProviderFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Certainty {
    Unconsumed,
    Assumed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    Configuration,
    Connect,
    HttpStatus,
    KeyOrAccount,
    Timeout,
    Transport,
    Protocol,
    Limit,
    ProviderError,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalReason {
    SchemaTooComplex,
    TooManyStrictTools,
    TooManyOptionalParameters,
    TooManyUnionParameters,
    SchemaUnsupported,
    PromptTooLong,
    MaxTokens,
    InvalidRequestOther,
    RequestTooLarge,
    Unparsed,
}

impl RefusalReason {
    // A row matches when the lowercased message holds every one of its fragments; the first row wins.
    const PATTERNS: [(Self, &'static [&'static str]); 19] = [
        (Self::SchemaTooComplex, &["too complex"]),
        (Self::TooManyOptionalParameters, &["optional param"]),
        (Self::TooManyUnionParameters, &["union"]),
        (Self::TooManyUnionParameters, &["anyof"]),
        (Self::TooManyUnionParameters, &["type array"]),
        (Self::TooManyStrictTools, &["strict", "tool", "limit"]),
        (Self::TooManyStrictTools, &["strict", "tool", "maximum"]),
        (Self::TooManyStrictTools, &["strict", "tool", "too many"]),
        (Self::TooManyStrictTools, &["strict", "tool", "count"]),
        (Self::SchemaUnsupported, &["unsupported", "schema"]),
        (Self::SchemaUnsupported, &["not supported", "schema"]),
        (Self::SchemaUnsupported, &["unsupported", "tools."]),
        (Self::SchemaUnsupported, &["not supported", "tools."]),
        (Self::PromptTooLong, &["prompt is too long"]),
        (Self::PromptTooLong, &["prompt too long"]),
        (Self::PromptTooLong, &["context window"]),
        (Self::PromptTooLong, &["context limit"]),
        (Self::PromptTooLong, &["maximum", "input"]),
        (Self::MaxTokens, &["max_tokens"]),
    ];

    pub(crate) fn classify(status: u16, body: &[u8]) -> Self {
        if status == 413 {
            return Self::RequestTooLarge;
        }
        let body = &body[..body.len().min(MAX_REFUSAL_BODY)];
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(body) else {
            return Self::Unparsed;
        };
        let Some(kind) = value["error"]["type"].as_str() else {
            return Self::Unparsed;
        };
        if kind == "request_too_large" {
            return Self::RequestTooLarge;
        }
        let message = value["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase();
        Self::PATTERNS
            .iter()
            .find(|(_, fragments)| fragments.iter().all(|fragment| message.contains(fragment)))
            .map_or(Self::InvalidRequestOther, |(reason, _)| *reason)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SchemaTooComplex => "schema_too_complex",
            Self::TooManyStrictTools => "too_many_strict_tools",
            Self::TooManyOptionalParameters => "too_many_optional_parameters",
            Self::TooManyUnionParameters => "too_many_union_parameters",
            Self::SchemaUnsupported => "schema_unsupported",
            Self::PromptTooLong => "prompt_too_long",
            Self::MaxTokens => "max_tokens",
            Self::InvalidRequestOther => "invalid_request_other",
            Self::RequestTooLarge => "request_too_large",
            Self::Unparsed => "unparsed",
        }
    }
}

// Why the caller never sees a tool call the provider made: the next request, echoing it, would be refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolFault {
    Depth,
    IdLength,
    Name,
}

impl ToolFault {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Depth => "tool_depth",
            Self::IdLength => "tool_id_length",
            Self::Name => "tool_name",
        }
    }
}

// Where a text answer's stream stopped reading as the provider's: at one of its events, or once it was read to its end.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamFault {
    Frame,
    MessageStart,
    BlockStart,
    BlockDelta,
    BlockStop,
    MessageDelta,
    MessageStop,
    StopReason,
    UnfinishedCall,
    CutOff,
}

impl StreamFault {
    pub(crate) fn reading(event: &serde_json::Value) -> Self {
        match event["type"].as_str() {
            Some("message_start") => Self::MessageStart,
            Some("content_block_start") => Self::BlockStart,
            Some("content_block_delta") => Self::BlockDelta,
            Some("content_block_stop") => Self::BlockStop,
            Some("message_delta") => Self::MessageDelta,
            Some("message_stop") => Self::MessageStop,
            Some(_) | None => Self::Frame,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Frame => "frame",
            Self::MessageStart => "message_start",
            Self::BlockStart => "content_block_start",
            Self::BlockDelta => "content_block_delta",
            Self::BlockStop => "content_block_stop",
            Self::MessageDelta => "message_delta",
            Self::MessageStop => "message_stop",
            Self::StopReason => "stop_reason",
            Self::UnfinishedCall => "unfinished_call",
            Self::CutOff => "cut_off",
        }
    }
}

#[derive(Clone)]
pub struct ProviderFailure {
    pub code: FailureCode,
    pub certainty: Certainty,
    pub kind: FailureKind,
    pub http_status: Option<u16>,
    pub request_id: Option<String>,
    pub key_account_fault: bool,
    pub refusal: Option<RefusalReason>,
    pub tool: Option<ToolFault>,
    pub stream: Option<StreamFault>,
}

impl ProviderFailure {
    pub(crate) fn new(code: FailureCode, certainty: Certainty, kind: FailureKind) -> Self {
        Self {
            code,
            certainty,
            kind,
            http_status: None,
            request_id: None,
            key_account_fault: false,
            refusal: None,
            tool: None,
            stream: None,
        }
    }

    pub(crate) fn protocol() -> Self {
        Self::new(
            FailureCode::ProviderFailed,
            Certainty::Assumed,
            FailureKind::Protocol,
        )
    }

    pub(crate) fn tool(fault: ToolFault) -> Self {
        Self {
            tool: Some(fault),
            ..Self::protocol()
        }
    }

    // Names where the stream broke, which only a fault of the provider's protocol has.
    pub(crate) fn at(self, fault: StreamFault) -> Self {
        let is_stream_fault = self.kind == FailureKind::Protocol && self.tool.is_none();
        Self {
            stream: is_stream_fault.then_some(fault),
            ..self
        }
    }

    pub(crate) fn limit() -> Self {
        Self::new(
            FailureCode::ProviderFailed,
            Certainty::Assumed,
            FailureKind::Limit,
        )
    }

    pub(crate) fn configuration() -> Self {
        Self::new(
            FailureCode::ProviderUnavailable,
            Certainty::Unconsumed,
            FailureKind::Configuration,
        )
    }

    // The service's own bound the answer broke, as the label it is reported under; the provider did not fail.
    pub fn service_bound(&self) -> Option<&'static str> {
        match (self.tool, self.kind) {
            (Some(fault), _) => Some(fault.as_str()),
            (None, FailureKind::Limit) => Some("answer_bound"),
            (None, _) => None,
        }
    }

    pub(crate) fn status(status: u16, request_id: Option<String>, body: &[u8]) -> Self {
        let key_account_fault = matches!(status, 401..=403);
        let rejected = matches!(status, 400 | 413 | 422);
        Self {
            code: if rejected {
                FailureCode::ProviderRejected
            } else {
                FailureCode::ProviderUnavailable
            },
            certainty: Certainty::Unconsumed,
            kind: if key_account_fault {
                FailureKind::KeyOrAccount
            } else {
                FailureKind::HttpStatus
            },
            http_status: Some(status),
            request_id,
            key_account_fault,
            refusal: rejected.then(|| RefusalReason::classify(status, body)),
            tool: None,
            stream: None,
        }
    }
}

impl std::fmt::Debug for ProviderFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderFailure")
            .field("code", &self.code)
            .field("certainty", &self.certainty)
            .field("kind", &self.kind)
            .field("http_status", &self.http_status)
            .field("key_account_fault", &self.key_account_fault)
            .field("refusal", &self.refusal.map(RefusalReason::as_str))
            .field("tool", &self.tool.map(ToolFault::as_str))
            .field("stream", &self.stream.map(StreamFault::as_str))
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    Completed,
    ToolCalls,
    Truncated,
    Declined,
}

impl Stop {
    // The answer stopped before the model was done, so its last tool call can be unfinished.
    pub fn is_early(self) -> bool {
        match self {
            Self::Truncated | Self::Declined => true,
            Self::Completed | Self::ToolCalls => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub cache_creation_5m_input_tokens: u64,
    pub cache_creation_1h_input_tokens: u64,
    pub output_tokens: u64,
}

pub enum TextEvent<'a> {
    Text {
        delta: String,
    },
    ToolCall {
        id: &'a str,
        name: &'a str,
        input: &'a serde_json::Value,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnswerBound {
    pub stream: usize,
    pub content: usize,
}

impl AnswerBound {
    pub fn new(max_tokens: u32) -> Self {
        let tokens = usize::try_from(max_tokens).unwrap_or(usize::MAX);
        let stream = tokens
            .saturating_mul(ANSWER_BYTES_PER_TOKEN)
            .saturating_add(ANSWER_BYTES_BASE)
            .min(MAX_PROVIDER_RESPONSE);
        Self {
            stream,
            content: tokens
                .saturating_mul(ANSWER_CONTENT_BYTES_PER_TOKEN)
                .saturating_add(ANSWER_CONTENT_BASE)
                .min(stream),
        }
    }
}

pub struct TextOutcome {
    pub usage: Option<Usage>,
    pub message: Option<AssistantMessage>,
    pub stop: Option<Stop>,
    pub failure: Option<ProviderFailure>,
    pub request_id: Option<String>,
    pub http_status: Option<u16>,
}

impl TextOutcome {
    pub(crate) fn failed(failure: ProviderFailure) -> Self {
        Self {
            request_id: failure.request_id.clone(),
            http_status: failure.http_status,
            usage: None,
            message: None,
            stop: None,
            failure: Some(failure),
        }
    }
}

// What a JSON text's bytes say of its parsed form, read before parsing: how deep it nests and how many values it opens.
pub(crate) struct JsonShape {
    pub(crate) depth: usize,
    pub(crate) openings: usize,
}

impl JsonShape {
    pub(crate) fn of(json: &[u8]) -> Self {
        let mut shape = Self {
            depth: 0,
            openings: 0,
        };
        let (mut open, mut quoted, mut escaped) = (0usize, false, false);
        for byte in json {
            if quoted {
                match (escaped, byte) {
                    (true, _) => escaped = false,
                    (false, b'\\') => escaped = true,
                    (false, b'"') => quoted = false,
                    _ => {}
                }
                continue;
            }
            match byte {
                b'"' => quoted = true,
                b'[' | b'{' => {
                    open += 1;
                    shape.depth = shape.depth.max(open);
                    shape.openings += 1;
                }
                b',' | b':' => shape.openings += 1,
                b']' | b'}' => open = open.saturating_sub(1),
                _ => {}
            }
        }
        shape
    }
}

pub(crate) fn request_id(value: Option<&str>) -> Option<String> {
    value
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anthropic(kind: &str, message: &str) -> Vec<u8> {
        serde_json::to_vec(
            &serde_json::json!({"type":"error","error":{"type":kind,"message":message}}),
        )
        .unwrap()
    }

    #[test]
    fn refusals_classify_from_the_provider_error_into_a_fixed_label() {
        for (status, body, reason) in [
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "Schema is too complex for compilation.",
                ),
                RefusalReason::SchemaTooComplex,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "Too many strict tools: a request may define at most 20 tools with strict: true.",
                ),
                RefusalReason::TooManyStrictTools,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "The number of strict tools exceeds the limit of 20.",
                ),
                RefusalReason::TooManyStrictTools,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "Too many optional parameters across strict tool schemas (36 > 24).",
                ),
                RefusalReason::TooManyOptionalParameters,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "Too many parameters with union types in strict tool schemas.",
                ),
                RefusalReason::TooManyUnionParameters,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "tools.3.custom.input_schema: anyOf is limited to 16 parameters.",
                ),
                RefusalReason::TooManyUnionParameters,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "tools.0.custom.input_schema: The 'format' keyword value 'hostname' is not supported.",
                ),
                RefusalReason::SchemaUnsupported,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "Unsupported JSON schema property 'minItems' in tool schema.",
                ),
                RefusalReason::SchemaUnsupported,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "prompt is too long: 214213 tokens > 200000 maximum",
                ),
                RefusalReason::PromptTooLong,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "input length and `max_tokens` exceed context limit: 188240 + 21333 > 200000, decrease input length or `max_tokens` and try again",
                ),
                RefusalReason::PromptTooLong,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "max_tokens: 100000 > 64000, which is the maximum allowed number of output tokens for claude-opus-5",
                ),
                RefusalReason::MaxTokens,
            ),
            (
                400,
                anthropic(
                    "invalid_request_error",
                    "messages: text content blocks must be non-empty",
                ),
                RefusalReason::InvalidRequestOther,
            ),
            (
                413,
                anthropic(
                    "request_too_large",
                    "Request exceeds the maximum allowed number of bytes.",
                ),
                RefusalReason::RequestTooLarge,
            ),
            (
                413,
                b"<html>413 Request Entity Too Large</html>".to_vec(),
                RefusalReason::RequestTooLarge,
            ),
            (
                400,
                anthropic(
                    "request_too_large",
                    "Request exceeds the maximum allowed number of bytes.",
                ),
                RefusalReason::RequestTooLarge,
            ),
            (
                400,
                b"<html>Bad Request</html>".to_vec(),
                RefusalReason::Unparsed,
            ),
            (
                422,
                br#"{"message":"unprocessable"}"#.to_vec(),
                RefusalReason::Unparsed,
            ),
            (400, Vec::new(), RefusalReason::Unparsed),
        ] {
            assert_eq!(
                RefusalReason::classify(status, &body),
                reason,
                "{}",
                String::from_utf8_lossy(&body)
            );
            assert_eq!(serde_json::to_value(reason).unwrap(), reason.as_str());
        }
    }

    #[test]
    fn a_refusal_carries_its_label_and_debug_never_shows_the_message() {
        let failure = ProviderFailure::status(
            400,
            Some("req_011".into()),
            &anthropic(
                "invalid_request_error",
                "Schema is too complex: PRIVATE_TOOL_NAME",
            ),
        );
        assert_eq!(failure.refusal, Some(RefusalReason::SchemaTooComplex));
        let debug = format!("{failure:?}");
        assert!(debug.contains("schema_too_complex"));
        assert!(!debug.contains("PRIVATE_TOOL_NAME"));
        assert_eq!(
            ProviderFailure::status(429, None, &anthropic("rate_limit_error", "slow down")).refusal,
            None
        );
    }
}
