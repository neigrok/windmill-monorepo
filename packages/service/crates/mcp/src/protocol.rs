use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::arguments::Sent;
use crate::protocol_version::ProtocolVersion;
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

    pub fn no_method() -> RpcError {
        RpcError::new(-32600, "\"method\" must be a string".to_owned())
    }

    pub fn unknown_method(method: &str) -> RpcError {
        RpcError::new(-32601, format!("unknown method: {method}"))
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
        let message = format!("no such resource: \"{uri}\" \u{2014} call resources/list");
        RpcError::new(-32002, message)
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

    pub fn body(&self) -> WireText {
        WireText::new(&self.error().answering(&Value::Null))
    }
}

// The one message a POST carries, read from its body whole.
#[derive(Debug, PartialEq)]
pub struct PostedBody(Map<String, Value>);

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
        let Ok(sent) = serde_json::from_slice::<Value>(body) else {
            return Err(TransportRefusal::Unparsable);
        };

        match sent {
            Value::Object(fields) => Ok(PostedBody(fields)),
            Value::Array(_) => Err(TransportRefusal::Batch),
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

    pub fn message(&self) -> Message<'_> {
        let fields = &self.0;
        let answers = fields.contains_key("result") || fields.contains_key("error");

        match (fields.get("id"), fields.get("method")) {
            (Some(id), Some(Value::String(method))) => Message::Request {
                id,
                method,
                params: fields.get("params").unwrap_or(&Value::Null),
            },
            (None, Some(Value::String(_))) => Message::Notification,
            (Some(_), None) if answers => Message::Response,
            (id, Some(_) | None) => Message::Invalid {
                id: id.unwrap_or(&Value::Null),
                error: RpcError::no_method(),
            },
        }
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
    Notification,
    Response,
    Invalid {
        id: &'a Value,
        error: RpcError,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_carries_one_message_and_anything_else_is_refused_by_what_it_is() {
        let bodies: [&[u8]; 5] = [br#"{"id":1}"#, b"[7, {}]", br#""ping""#, b"ping", b""];

        let read = bodies.map(PostedBody::new);

        let message = Map::from_iter([("id".to_owned(), json!(1))]);
        assert_eq!(
            read,
            [
                Ok(PostedBody(message)),
                Err(TransportRefusal::Batch),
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
            refusals.iter().map(|refusal| refusal.body().into_string()).collect();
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
