use std::fmt;

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};

use crate::protocol_version::ProtocolVersion;
use crate::wire::WireText;

// A name as an answer says it back: its first 64 characters, so that a long one is not sent back whole.
#[derive(Clone, Copy, Debug)]
pub struct Named<'a>(&'a str);

impl<'a> Named<'a> {
    pub const SHOWN: usize = 64;

    pub fn new(name: &'a str) -> Named<'a> {
        Named(name)
    }
}

impl fmt::Display for Named<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.char_indices().nth(Self::SHOWN) {
            Some((end, _)) => write!(formatter, "{}\u{2026}", &self.0[..end]),
            None => formatter.write_str(self.0),
        }
    }
}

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

    pub fn no_bearer() -> RpcError {
        let message = "authorization required: send a personal MCP key or an OAuth token as an Authorization bearer";
        RpcError::new(-32001, message.to_owned())
    }

    pub fn not_one_bearer() -> RpcError {
        let message = "the Authorization header must be sent once, as \"Bearer <token>\"";
        RpcError::new(-32001, message.to_owned())
    }

    pub fn no_method() -> RpcError {
        RpcError::new(-32600, "\"method\" must be a string".to_owned())
    }

    pub fn no_id() -> RpcError {
        let message = format!(
            "invalid request: \"id\" must be a string or a number, at most {} bytes long; only a notification has none",
            Message::MOST_ID_BYTES
        );
        RpcError::new(-32600, message)
    }

    pub fn unknown_method(method: &str) -> RpcError {
        RpcError::new(-32601, format!("unknown method: {}", Named::new(method)))
    }

    pub fn params_no_object() -> RpcError {
        RpcError::new(-32602, "\"params\" must be an object".to_owned())
    }

    pub fn not_a_string(param: &str) -> RpcError {
        RpcError::new(-32602, format!("\"{param}\" must be a string"))
    }

    pub fn no_tool_named() -> RpcError {
        RpcError::new(-32602, "tools/call requires a \"name\"".to_owned())
    }

    pub fn no_such_resource(uri: &str) -> RpcError {
        let message = format!(
            "no such resource: \"{}\" \u{2014} call resources/list",
            Named::new(uri)
        );
        RpcError::new(-32002, message)
    }

    // The error answering the message `id`, null where the message named none.
    pub fn answering(&self, id: &Value) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": self.code, "message": self.message}})
    }

    // The whole body of a refused request, of which no message was answered.
    pub fn body(&self) -> WireText {
        WireText::new(&self.answering(&Value::Null))
    }
}

// What the transport refuses before any message is answered, each a null-id JSON-RPC error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportRefusal {
    OriginRefused,
    VersionUnsupported(String),
    TooLong { most: usize },
    TooDense { most: usize },
    Unparsable,
    NotAMessage(&'static str),
    Batch,
    CallerExchanges { most: usize },
    CallerHeld { asked: usize, most: usize },
    NoRoom,
    CallerAnswers { asked: usize, most: usize },
    NoAnswerRoom,
    Stopping,
}

impl TransportRefusal {
    // The HTTP status it is answered with: a `503` is worth sending again, every other needs another request.
    pub fn status(&self) -> u16 {
        match self {
            TransportRefusal::OriginRefused => 403,
            TransportRefusal::TooLong { .. } | TransportRefusal::TooDense { .. } => 413,
            TransportRefusal::VersionUnsupported(_)
            | TransportRefusal::Unparsable
            | TransportRefusal::NotAMessage(_)
            | TransportRefusal::Batch => 400,
            TransportRefusal::CallerExchanges { .. }
            | TransportRefusal::CallerHeld { .. }
            | TransportRefusal::NoRoom
            | TransportRefusal::CallerAnswers { .. }
            | TransportRefusal::NoAnswerRoom
            | TransportRefusal::Stopping => 503,
        }
    }

    pub fn error(&self) -> RpcError {
        match self {
            TransportRefusal::OriginRefused => {
                RpcError::new(-32600, "origin not allowed".to_owned())
            }
            TransportRefusal::VersionUnsupported(version) => {
                let spoken: Vec<&str> =
                    ProtocolVersion::all().into_iter().map(ProtocolVersion::name).collect();
                let version = Named::new(version).to_string();
                RpcError::new(
                    -32600,
                    format!(
                        "MCP-Protocol-Version {version:?} is not one this server speaks: {}",
                        spoken.join(", ")
                    ),
                )
            }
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
            TransportRefusal::Batch => RpcError::new(
                -32600,
                "batches are not supported: send one message a request".to_owned(),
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
            // What was called has run by the time its answer finds no room, so both of these say how to read it.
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
            TransportRefusal::Stopping => {
                RpcError::new(-32001, "the server is restarting; retry shortly".to_owned())
            }
        }
    }
}

// A message by what it is, decided here alone for whoever reads one: a request, one that is answered nothing, or none.
#[derive(Debug)]
pub enum Message<'a> {
    Request {
        id: &'a RawValue,
        method: String,
        params: Option<&'a RawValue>,
    },
    // A notification, or the client's own response.
    Unanswered,
    Invalid {
        id: &'a RawValue,
        error: RpcError,
    },
}

impl<'a> Message<'a> {
    // An answer says the id back, so a longer one is no request's.
    pub const MOST_ID_BYTES: usize = 1024;

    // Its id and its parameters stay the text they were sent as.
    pub fn new(body: &'a [u8]) -> Result<Message<'a>, TransportRefusal> {
        let Ok(sent) = serde_json::from_slice::<&RawValue>(body) else {
            return Err(TransportRefusal::Unparsable);
        };
        let sent: MessageIn<'a> = match sent.get().as_bytes() {
            [b'{', ..] => {
                serde_json::from_str(sent.get()).map_err(|_| TransportRefusal::Unparsable)?
            }
            [b'[', ..] => return Err(TransportRefusal::Batch),
            [b'"', ..] => return Err(TransportRefusal::NotAMessage("string")),
            [b't' | b'f', ..] => return Err(TransportRefusal::NotAMessage("boolean")),
            [b'n', ..] => return Err(TransportRefusal::NotAMessage("null")),
            _ => return Err(TransportRefusal::NotAMessage("number")),
        };

        let method = sent.method.map(|method| serde_json::from_str::<String>(method.get()).ok());
        let answers = sent.result.is_some() || sent.error.is_some();
        let id = sent.id.filter(|id| Self::is_id(id));

        Ok(match (sent.id, method) {
            (None, Some(Some(_))) => Message::Unanswered,
            (Some(_), None) if answers => Message::Unanswered,
            (Some(_), Some(Some(method))) => match id {
                Some(id) => Message::Request {
                    id,
                    method,
                    params: sent.params,
                },
                None => Message::Invalid {
                    id: RawValue::NULL,
                    error: RpcError::no_id(),
                },
            },
            (_, Some(None) | None) => Message::Invalid {
                id: id.unwrap_or(RawValue::NULL),
                error: RpcError::no_method(),
            },
        })
    }

    // MCP lets no request have a null id.
    pub fn is_id(sent: &RawValue) -> bool {
        let text = sent.get();
        let opens = text.as_bytes().first();
        text.len() <= Self::MOST_ID_BYTES && matches!(opens, Some(b'"' | b'-' | b'0'..=b'9'))
    }
}

// A message's own members, each none only where it was not sent: one that was sent as null is there.
#[derive(Deserialize)]
struct MessageIn<'a> {
    #[serde(borrow, default, deserialize_with = "MessageIn::sent")]
    id: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "MessageIn::sent")]
    method: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "MessageIn::sent")]
    params: Option<&'a RawValue>,
    #[serde(default, deserialize_with = "MessageIn::sent")]
    result: Option<IgnoredAny>,
    #[serde(default, deserialize_with = "MessageIn::sent")]
    error: Option<IgnoredAny>,
}

impl MessageIn<'_> {
    fn sent<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        member: D,
    ) -> Result<Option<T>, D::Error> {
        T::deserialize(member).map(Some)
    }
}

// The one message a POST carries, its parameters parsed for the tool that takes them.
#[derive(Debug, PartialEq)]
pub enum PostedBody {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Unanswered,
    Invalid {
        id: Value,
        error: RpcError,
    },
}

impl PostedBody {
    // Many times the longest call an agent writes; `MOST_MARKS` bounds what it takes parsed.
    pub const MOST_BYTES: usize = 1024 * 1024;

    // The longest import a product takes, each of its 10 000 steps with six fields, has 140 000 marks.
    pub const MOST_MARKS: usize = 200_000;

    // Its marks are counted before it is parsed, since it is they and not its length that its memory grows by.
    pub fn new(body: &[u8]) -> Result<PostedBody, TransportRefusal> {
        if PostedBody::marks(body) > PostedBody::MOST_MARKS {
            return Err(TransportRefusal::TooDense {
                most: PostedBody::MOST_MARKS,
            });
        }

        Ok(match Message::new(body)? {
            Message::Request { id, method, params } => PostedBody::Request {
                id: PostedBody::parsed(id)?,
                method,
                params: PostedBody::parsed(params.unwrap_or(RawValue::NULL))?,
            },
            Message::Unanswered => PostedBody::Unanswered,
            Message::Invalid { id, error } => PostedBody::Invalid {
                id: PostedBody::parsed(id)?,
                error,
            },
        })
    }

    pub fn parsed(sent: &RawValue) -> Result<Value, TransportRefusal> {
        serde_json::from_str(sent.get()).map_err(|_| TransportRefusal::Unparsable)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_a_request_is_answered_nothing_or_is_refused_by_the_members_it_has() {
        let longest = format!(r#"{{"id":"{}","method":"ping"}}"#, "7".repeat(1_022));
        let longer = longest.replace(r#""id":""#, r#""id":"7"#);
        let bodies = [
            r#" {"id":1,"method":"tools/call","params":{"name":"garden_dig"}}"#,
            r#"{"jsonrpc":"2.0","id":"a","method":"ping"}"#,
            &longest,
            &longer,
            r#"{"id":null,"method":"ping"}"#,
            r#"{"id":{"a":[1]},"method":"ping"}"#,
            r#"{"id":2}"#,
            r#"{"id":3,"method":7,"result":{}}"#,
            r#"{"method":null}"#,
            r#"{"method":"notifications/initialized"}"#,
            r#"{"id":4,"result":null}"#,
            r#"{"id":null,"error":{}}"#,
        ];

        let read = bodies.map(|body| PostedBody::new(body.as_bytes()).unwrap());

        let request = |id: Value, method: &str, params: Value| PostedBody::Request {
            id,
            method: method.to_owned(),
            params,
        };
        let invalid = |id: Value, error: RpcError| PostedBody::Invalid { id, error };
        assert_eq!(
            read,
            [
                request(json!(1), "tools/call", json!({"name": "garden_dig"})),
                request(json!("a"), "ping", Value::Null),
                request(json!("7".repeat(1_022)), "ping", Value::Null),
                invalid(Value::Null, RpcError::no_id()),
                invalid(Value::Null, RpcError::no_id()),
                invalid(Value::Null, RpcError::no_id()),
                invalid(json!(2), RpcError::no_method()),
                invalid(json!(3), RpcError::no_method()),
                invalid(Value::Null, RpcError::no_method()),
                PostedBody::Unanswered,
                PostedBody::Unanswered,
                PostedBody::Unanswered,
            ]
        );
    }

    #[test]
    fn a_body_that_holds_no_one_message_is_refused_by_what_it_is() {
        let bodies = [
            "[7, {}]",
            r#""ping""#,
            "-7",
            "false",
            "null",
            "ping",
            "",
            r#"{"id":1,"method":"ping""#,
            r#"{"id":1,"method":"ping","method":"tools/list"}"#,
        ];

        let refused = bodies.map(|body| Message::new(body.as_bytes()).unwrap_err());

        assert_eq!(
            refused,
            [
                TransportRefusal::Batch,
                TransportRefusal::NotAMessage("string"),
                TransportRefusal::NotAMessage("number"),
                TransportRefusal::NotAMessage("boolean"),
                TransportRefusal::NotAMessage("null"),
                TransportRefusal::Unparsable,
                TransportRefusal::Unparsable,
                TransportRefusal::Unparsable,
                TransportRefusal::Unparsable,
            ]
        );
    }

    #[test]
    fn a_name_is_said_back_up_to_its_first_64_characters() {
        let whole = "é".repeat(64);
        let longer = "é".repeat(1_000_000);

        let said = [
            RpcError::unknown_method(&whole),
            RpcError::unknown_method(&longer),
            RpcError::no_such_resource(&longer),
            TransportRefusal::VersionUnsupported(longer).error(),
        ]
        .map(|error| error.message);

        assert_eq!(
            said,
            [
                format!("unknown method: {whole}"),
                format!("unknown method: {whole}…"),
                format!("no such resource: \"{whole}…\" — call resources/list"),
                format!(
                    "MCP-Protocol-Version \"{whole}…\" is not one this server speaks: 2025-06-18, 2025-03-26, 2024-11-05"
                ),
            ]
        );
    }

    #[test]
    fn a_message_of_too_many_marks_is_refused_unparsed_and_a_mark_in_a_string_is_not_one() {
        let marks = |count: usize| format!("[{}0]", "0,".repeat(count - 1));
        let said = serde_json::to_string(&"{[,:\\\"".repeat(200_000)).unwrap();
        let bodies = [marks(200_000), marks(200_001), said];

        let counted = bodies.each_ref().map(|body| PostedBody::marks(body.as_bytes()));
        let refused = bodies.map(|body| PostedBody::new(body.as_bytes()).err());

        assert_eq!(counted, [200_000, 200_001, 0]);
        assert_eq!(
            refused,
            [
                Some(TransportRefusal::Batch),
                Some(TransportRefusal::TooDense { most: 200_000 }),
                Some(TransportRefusal::NotAMessage("string")),
            ]
        );
    }

    #[test]
    fn each_transport_refusal_answers_a_null_id_error_in_its_own_words() {
        let refusals = [
            TransportRefusal::TooLong { most: 1_000_000 },
            TransportRefusal::TooDense { most: 1_000 },
            TransportRefusal::OriginRefused,
            TransportRefusal::VersionUnsupported("2023-01-01".to_owned()),
            TransportRefusal::Unparsable,
            TransportRefusal::NotAMessage("string"),
            TransportRefusal::Batch,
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
            TransportRefusal::Stopping,
        ];

        let bodies: Vec<String> =
            refusals.iter().map(|refusal| refusal.error().body().into_string()).collect();
        assert_eq!(
            bodies,
            [
                r#"{"error":{"code":-32600,"message":"a message is at most 1000000 bytes, and this one is longer: send the work in several calls, a long import a part at a time"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"a message holds at most 1000 of the marks { [ , : outside its strings, and this one holds more: send the work in several calls, a long import a part at a time"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"origin not allowed"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"MCP-Protocol-Version \"2023-01-01\" is not one this server speaks: 2025-06-18, 2025-03-26, 2024-11-05"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32700,"message":"parse error"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"invalid request: a message is a JSON object, got string"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32600,"message":"batches are not supported: send one message a request"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"this account has 4 requests under way, the most it may; retry shortly"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"this account's requests and unread answers would hold 80000000 bytes, past the 70000000 they may: read the answers under way, then retry"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"the server has no room for this request just now; retry shortly"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"this account's requests and unread answers would hold 40000000 bytes with this answer, past the 30000000 they may. What was called has run: read the answers under way, then retry with the same request id and body"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"the server has no room for this answer just now. What was called has run: retry shortly with the same request id and body"},"id":null,"jsonrpc":"2.0"}"#,
                r#"{"error":{"code":-32001,"message":"the server is restarting; retry shortly"},"id":null,"jsonrpc":"2.0"}"#,
            ]
        );
    }
}
