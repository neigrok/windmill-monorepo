use serde::Serialize;
use serde_json::{Value, json};

use crate::arguments::Sent;
use crate::protocol_version::ProtocolVersion;
use crate::sessions::SessionId;
use crate::wire::WireText;

// A JSON-RPC error: its code, and the sentence its client reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    pub fn new(code: i64, message: String) -> RpcError {
        RpcError { code, message }
    }

    // The error answering the message `id`, null where the message named none.
    pub fn answering(&self, id: &Value) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": self.code, "message": self.message}})
    }
}

// What the transport refuses before any message is answered, each a null-id JSON-RPC error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportRefusal {
    OriginRefused,
    HeaderUnreadable(&'static str),
    VersionUnsupported(String),
    VersionNotAgreed {
        sent: ProtocolVersion,
        agreed: ProtocolVersion,
    },
    TooLong {
        most: usize,
    },
    TooDense {
        most: usize,
    },
    Unparsable,
    NotAMessage(&'static str),
    InitializeNotified,
    SessionMissing,
    SessionUnknown,
    BatchUnsupported(ProtocolVersion),
    BatchEmpty,
    BatchTooLong {
        cap: usize,
        sent: usize,
    },
    CallerExchanges {
        most: usize,
    },
    CallerHeld {
        asked: usize,
        most: usize,
    },
    NoRoom,
    CallerAnswers {
        asked: usize,
        most: usize,
    },
    NoAnswerRoom,
    BatchAnswers {
        most: usize,
    },
    Stopping,
}

impl TransportRefusal {
    pub fn error(&self) -> RpcError {
        match self {
            TransportRefusal::OriginRefused => {
                RpcError::new(-32600, "origin not allowed".to_owned())
            }
            TransportRefusal::HeaderUnreadable(header) => RpcError::new(
                -32600,
                format!("{header} must be one or more visible ASCII characters"),
            ),
            TransportRefusal::VersionUnsupported(version) => {
                let spoken: Vec<&str> =
                    ProtocolVersion::all().into_iter().map(ProtocolVersion::name).collect();
                RpcError::new(
                    -32600,
                    format!(
                        "MCP-Protocol-Version {version:?} is not one this server speaks: {}",
                        spoken.join(", ")
                    ),
                )
            }
            TransportRefusal::VersionNotAgreed { sent, agreed } => RpcError::new(
                -32600,
                format!(
                    "MCP-Protocol-Version {} is not this session's: it agreed {}",
                    sent.name(),
                    agreed.name()
                ),
            ),
            TransportRefusal::TooLong { most } => RpcError::new(
                -32600,
                format!(
                    "a message is at most {most} bytes, and this one is longer: send the work in several calls, a \
                     long import a part at a time"
                ),
            ),
            TransportRefusal::TooDense { most } => RpcError::new(
                -32600,
                format!(
                    "a message holds at most {most} of the marks {{ [ , : outside its strings, and this one holds \
                     more: send the work in several calls, a long import a part at a time"
                ),
            ),
            TransportRefusal::Unparsable => RpcError::new(-32700, "parse error".to_owned()),
            TransportRefusal::NotAMessage(given) => RpcError::new(
                -32600,
                format!("invalid request: a message is a JSON object, got {given}"),
            ),
            TransportRefusal::InitializeNotified => RpcError::new(
                -32600,
                "initialize must be a request with an id: its answer carries the session"
                    .to_owned(),
            ),
            TransportRefusal::SessionMissing => RpcError::new(
                -32600,
                format!("{} header required", TransportHeaders::SESSION),
            ),
            TransportRefusal::SessionUnknown => {
                RpcError::new(-32001, "unknown or expired session".to_owned())
            }
            TransportRefusal::BatchUnsupported(version) => RpcError::new(
                -32600,
                format!(
                    "batches are not supported: this session speaks {}, which sends one message a request",
                    version.name()
                ),
            ),
            TransportRefusal::BatchEmpty => RpcError::new(
                -32600,
                "invalid request: a batch holds at least one message".to_owned(),
            ),
            TransportRefusal::BatchTooLong { cap, sent } => RpcError::new(
                -32600,
                format!("a batch holds at most {cap} messages, got {sent}"),
            ),
            TransportRefusal::CallerExchanges { most } => RpcError::new(
                -32001,
                format!(
                    "this account has {most} requests under way, the most it may; retry shortly"
                ),
            ),
            TransportRefusal::CallerHeld { asked, most } => RpcError::new(
                -32001,
                format!(
                    "this account's requests and unread answers would hold {asked} bytes, past the {most} they may: read the \
                     answers under way, then retry"
                ),
            ),
            TransportRefusal::NoRoom => RpcError::new(
                -32001,
                "the server has no room for this request just now; retry shortly".to_owned(),
            ),
            // What was called has run by the time its answer finds no room, so each of these three says how to read it.
            TransportRefusal::CallerAnswers { asked, most } => RpcError::new(
                -32001,
                format!(
                    "this account's requests and unread answers would hold {asked} bytes with this answer, past the \
                     {most} they may. What was called has run: read the answers under way, then retry with the same \
                     request id and body"
                ),
            ),
            TransportRefusal::NoAnswerRoom => RpcError::new(
                -32001,
                "the server has no room for this answer just now. What was called has run: retry shortly with the \
                 same request id and body"
                    .to_owned(),
            ),
            TransportRefusal::BatchAnswers { most } => RpcError::new(
                -32600,
                format!(
                    "this batch's answers are longer together than the {most} bytes the server holds. What was called \
                     has run: send fewer messages in one batch, each with the request id and body it had"
                ),
            ),
            TransportRefusal::Stopping => {
                RpcError::new(-32001, "the server is restarting; retry shortly".to_owned())
            }
        }
    }

    pub fn body(&self) -> WireText {
        WireText::new(&self.error().answering(&Value::Null))
    }
}

// The transport's headers as sent: each absent or visible ASCII, and the version one this server speaks.
#[derive(Debug, PartialEq, Eq)]
pub struct TransportHeaders {
    session: Option<SessionId>,
    version: Option<ProtocolVersion>,
}

impl TransportHeaders {
    pub const SESSION: &str = "Mcp-Session-Id";
    pub const VERSION: &str = "MCP-Protocol-Version";

    pub fn new(
        session: Option<&[u8]>,
        version: Option<&[u8]>,
    ) -> Result<TransportHeaders, TransportRefusal> {
        let unreadable = |sent: &[u8]| sent.is_empty() || !sent.iter().all(u8::is_ascii_graphic);
        if session.is_some_and(unreadable) {
            return Err(TransportRefusal::HeaderUnreadable(
                TransportHeaders::SESSION,
            ));
        }
        if version.is_some_and(unreadable) {
            return Err(TransportRefusal::HeaderUnreadable(
                TransportHeaders::VERSION,
            ));
        }

        let version = match version.map(String::from_utf8_lossy) {
            Some(sent) => match ProtocolVersion::named(&sent) {
                Some(spoken) => Some(spoken),
                None => return Err(TransportRefusal::VersionUnsupported(sent.into_owned())),
            },
            None => None,
        };

        let session = session.map(|sent| SessionId::new(&String::from_utf8_lossy(sent)));
        Ok(TransportHeaders { session, version })
    }

    pub fn session(&self) -> Option<&SessionId> {
        self.session.as_ref()
    }

    // A session speaks the version it agreed: a header naming another is refused, an absent one stands for it.
    pub fn require_agreed(&self, agreed: ProtocolVersion) -> Result<(), TransportRefusal> {
        match self.version {
            Some(sent) if sent != agreed => {
                Err(TransportRefusal::VersionNotAgreed { sent, agreed })
            }
            Some(_) | None => Ok(()),
        }
    }
}

// What one POST carries, read from its body whole: a message, or a batch of them.
#[derive(Debug, PartialEq)]
pub enum Messages {
    One(Value),
    Batch(Vec<Value>),
}

impl Messages {
    // The longest import a product takes, each of its 10 000 steps with six fields, has 140 000 marks.
    pub const MOST_MARKS: usize = 200_000;

    // Its marks are counted before it is parsed, since it is they and not its length that its memory grows by.
    pub fn new(body: &[u8]) -> Result<Messages, TransportRefusal> {
        if Messages::marks(body) > Messages::MOST_MARKS {
            return Err(TransportRefusal::TooDense {
                most: Messages::MOST_MARKS,
            });
        }
        let Ok(sent) = serde_json::from_slice::<Value>(body) else {
            return Err(TransportRefusal::Unparsable);
        };

        match sent {
            Value::Object(_) => Ok(Messages::One(sent)),
            Value::Array(batch) => Ok(Messages::Batch(batch)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                Err(TransportRefusal::NotAMessage(Sent::new(&sent).type_name()))
            }
        }
    }

    // How many values and keys the body holds, by the marks outside its strings that open, name or part them.
    pub fn marks(body: &[u8]) -> usize {
        let mut marks = 0;
        let mut in_string = false;
        let mut escaped = false;

        for &byte in body {
            match (in_string, byte) {
                (true, _) if escaped => escaped = false,
                (true, b'\\') => escaped = true,
                (_, b'"') => in_string = !in_string,
                (false, b'{' | b'[' | b',' | b':') => marks += 1,
                (true | false, _) => {}
            }
        }
        marks
    }
}

// A JSON-RPC message as sent: a request, a notification, the client's own response, or none of them.
#[derive(Debug, PartialEq, Eq)]
pub enum Message<'a> {
    Request {
        id: &'a Value,
        method: &'a str,
        params: &'a Value,
    },
    Notification {
        method: &'a str,
    },
    Response,
    Invalid {
        id: &'a Value,
        error: RpcError,
    },
}

impl<'a> Message<'a> {
    pub fn new(sent: &'a Value) -> Message<'a> {
        let Value::Object(fields) = sent else {
            let given = Sent::new(sent).type_name();
            let error = RpcError::new(
                -32600,
                format!("invalid request: a message is a JSON object, got {given}"),
            );
            return Message::Invalid {
                id: &Value::Null,
                error,
            };
        };

        let answers = fields.contains_key("result") || fields.contains_key("error");
        match (fields.get("id"), fields.get("method")) {
            (Some(id), Some(Value::String(method))) => Message::Request {
                id,
                method,
                params: &sent["params"],
            },
            (None, Some(Value::String(method))) => Message::Notification { method },
            (Some(_), None) if answers => Message::Response,
            (id, Some(_) | None) => Message::Invalid {
                id: id.unwrap_or(&Value::Null),
                error: RpcError::new(-32600, "\"method\" must be a string".to_owned()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_carries_one_message_or_a_batch_and_anything_else_is_refused_by_what_it_is() {
        let bodies: [&[u8]; 5] = [br#"{"id":1}"#, b"[7, {}]", br#""ping""#, b"ping", b""];

        let read = bodies.map(Messages::new);

        assert_eq!(
            read,
            [
                Ok(Messages::One(json!({"id": 1}))),
                Ok(Messages::Batch(vec![json!(7), json!({})])),
                Err(TransportRefusal::NotAMessage("string")),
                Err(TransportRefusal::Unparsable),
                Err(TransportRefusal::Unparsable),
            ]
        );
    }

    #[test]
    fn a_message_of_too_many_marks_is_refused_unparsed_and_a_mark_in_a_string_is_not_one() {
        let marks = |count: usize| format!("[{}0]", "0,".repeat(count - 1));
        let said = serde_json::to_string(&"{[,:\\\"".repeat(200_000)).unwrap();
        let bodies = [marks(200_000), marks(200_001), said];

        let counted = bodies.each_ref().map(|body| Messages::marks(body.as_bytes()));
        let refused = bodies.map(|body| Messages::new(body.as_bytes()).err());

        assert_eq!(counted, [200_000, 200_001, 0]);
        assert_eq!(
            refused,
            [
                None,
                Some(TransportRefusal::TooDense { most: 200_000 }),
                Some(TransportRefusal::NotAMessage("string")),
            ]
        );
    }

    #[test]
    fn the_transport_headers_are_absent_or_visible_ascii_and_the_version_is_one_spoken() {
        let read = [
            TransportHeaders::new(None, None),
            TransportHeaders::new(Some(b"0123abcd"), Some(b"2025-03-26")),
            TransportHeaders::new(Some(b"0123 abcd"), None),
            TransportHeaders::new(Some(b""), None),
            TransportHeaders::new(None, Some(b"2025-06-18\x01")),
            TransportHeaders::new(None, Some(b"2023-01-01")),
        ];

        assert_eq!(
            read,
            [
                Ok(TransportHeaders {
                    session: None,
                    version: None,
                }),
                Ok(TransportHeaders {
                    session: Some(SessionId::new("0123abcd")),
                    version: Some(ProtocolVersion::V2025_03_26),
                }),
                Err(TransportRefusal::HeaderUnreadable("Mcp-Session-Id")),
                Err(TransportRefusal::HeaderUnreadable("Mcp-Session-Id")),
                Err(TransportRefusal::HeaderUnreadable("MCP-Protocol-Version")),
                Err(TransportRefusal::VersionUnsupported(
                    "2023-01-01".to_owned()
                )),
            ]
        );
    }

    #[test]
    fn each_transport_refusal_answers_a_null_id_error_in_its_own_words() {
        let refusals = [
            TransportRefusal::TooLong { most: 1_000_000 },
            TransportRefusal::TooDense { most: 1_000 },
            TransportRefusal::OriginRefused,
            TransportRefusal::HeaderUnreadable("Mcp-Session-Id"),
            TransportRefusal::VersionUnsupported("2023-01-01".to_owned()),
            TransportRefusal::VersionNotAgreed {
                sent: ProtocolVersion::V2025_06_18,
                agreed: ProtocolVersion::V2025_03_26,
            },
            TransportRefusal::Unparsable,
            TransportRefusal::NotAMessage("string"),
            TransportRefusal::InitializeNotified,
            TransportRefusal::SessionMissing,
            TransportRefusal::SessionUnknown,
            TransportRefusal::BatchUnsupported(ProtocolVersion::V2025_06_18),
            TransportRefusal::BatchEmpty,
            TransportRefusal::BatchTooLong { cap: 4, sent: 5 },
            TransportRefusal::CallerExchanges { most: 4 },
            TransportRefusal::CallerHeld {
                asked: 80_000_000,
                most: 70_000_000,
            },
            TransportRefusal::NoRoom,
            TransportRefusal::CallerAnswers {
                asked: 40_000_000,
                most: 30_000_000,
            },
            TransportRefusal::NoAnswerRoom,
            TransportRefusal::BatchAnswers { most: 60_000_000 },
            TransportRefusal::Stopping,
        ];

        let bodies: Vec<String> =
            refusals.iter().map(|refusal| refusal.body().into_string()).collect();
        assert_eq!(
            bodies,
            [
                r#"{"error":{"code":-32600,"message":"a message is at most 1000000 bytes, and this one is longer: send the work in several calls, a long import a part at a time"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"a message holds at most 1000 of the marks { [ , : outside its strings, and this one holds more: send the work in several calls, a long import a part at a time"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"origin not allowed"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"Mcp-Session-Id must be one or more visible ASCII characters"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"MCP-Protocol-Version \"2023-01-01\" is not one this server speaks: 2025-06-18, 2025-03-26, 2024-11-05"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"MCP-Protocol-Version 2025-06-18 is not this session's: it agreed 2025-03-26"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32700,"message":"parse error"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"invalid request: a message is a JSON object, got string"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"initialize must be a request with an id: its answer carries the session"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"Mcp-Session-Id header required"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"unknown or expired session"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"batches are not supported: this session speaks 2025-06-18, which sends one message a request"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"invalid request: a batch holds at least one message"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"a batch holds at most 4 messages, got 5"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"this account has 4 requests under way, the most it may; retry shortly"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"this account's requests and unread answers would hold 80000000 bytes, past the 70000000 they may: read the answers under way, then retry"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"the server has no room for this request just now; retry shortly"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"this account's requests and unread answers would hold 40000000 bytes with this answer, past the 30000000 they may. What was called has run: read the answers under way, then retry with the same request id and body"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"the server has no room for this answer just now. What was called has run: retry shortly with the same request id and body"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"this batch's answers are longer together than the 60000000 bytes the server holds. What was called has run: send fewer messages in one batch, each with the request id and body it had"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"the server is restarting; retry shortly"},"id":null,"jsonrpc":"2.0"}"#,
            ]
        );
    }
}
