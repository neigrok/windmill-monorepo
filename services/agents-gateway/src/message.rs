use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::value::RawValue;
use service_mcp::protocol::{PostedBody, RpcError, TransportRefusal};
use service_mcp::protocol_version::ProtocolVersion;

// A request as far as the gateway reads it: the id its answer takes, and what it asks. Its arguments stay unparsed.
#[derive(Debug)]
pub struct SentRequest<'a> {
    id: &'a RawValue,
    asked: Asked,
}

impl<'a> SentRequest<'a> {
    // None for a notification or a client's own response, which are taken and answered nothing.
    pub fn new(body: &'a [u8]) -> Result<Option<Self>, TransportRefusal> {
        let message: MessageIn<'a> = match body.trim_ascii_start().first() {
            Some(b'{') => serde_json::from_slice(body).map_err(|_| TransportRefusal::Unparsable)?,
            Some(b'[') => return Err(TransportRefusal::Batch),
            Some(_) | None => match PostedBody::new(body) {
                Err(refusal) => return Err(refusal),
                Ok(_) => unreachable!("a JSON object opens with a brace"),
            },
        };

        let method = message.method.map(ParamsIn::text);
        let is_response = message.result.is_some() || message.error.is_some();
        let asked = match (message.id, method) {
            (None, Some(Some(_))) => return Ok(None),
            (Some(_), None) if is_response => return Ok(None),
            (Some(_), Some(Some(method))) => Asked::new(&method, message.params)?,
            (_, Some(None) | None) => Asked::Nothing(RpcError::no_method()),
        };

        Ok(Some(Self {
            id: message.id.unwrap_or(RawValue::NULL),
            asked,
        }))
    }

    pub fn id(&self) -> &'a RawValue {
        self.id
    }

    pub fn asked(&self) -> &Asked {
        &self.asked
    }
}

// What a request asks for, by which the gateway joins, passes on or answers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Introduction { version: ProtocolVersion },
    Tools,
    Documents,
    Call { tool: String },
    Document { uri: String },
    Templates,
    Ping,
    Nothing(RpcError),
}

impl Asked {
    pub fn new(method: &str, params: Option<&RawValue>) -> Result<Self, TransportRefusal> {
        let params = match params {
            None => ParamsIn::default(),
            Some(params) if params.get().starts_with('{') => {
                serde_json::from_str(params.get()).map_err(|_| TransportRefusal::Unparsable)?
            }
            Some(_) => return Ok(Self::Nothing(RpcError::params_no_object())),
        };

        Ok(match method {
            "initialize" => match params.protocol_version.map(ParamsIn::text) {
                Some(None) => Self::Nothing(RpcError::not_a_string("protocolVersion")),
                version => Self::Introduction {
                    version: ProtocolVersion::agreed(version.flatten().as_deref()),
                },
            },
            "tools/list" => Self::Tools,
            "resources/list" => Self::Documents,
            "tools/call" => match params.name.map(ParamsIn::text) {
                Some(None) => Self::Nothing(RpcError::not_a_string("name")),
                name => match name.flatten().filter(|name| !name.is_empty()) {
                    Some(tool) => Self::Call { tool },
                    None => Self::Nothing(RpcError::no_tool_named()),
                },
            },
            "resources/read" => match params.uri.map(ParamsIn::text) {
                Some(None) => Self::Nothing(RpcError::not_a_string("uri")),
                uri => Self::Document {
                    uri: uri.flatten().unwrap_or_default(),
                },
            },
            "resources/templates/list" => Self::Templates,
            "ping" => Self::Ping,
            unknown => Self::Nothing(RpcError::unknown_method(unknown)),
        })
    }

    // As a line names it: the method, where it is one the gateway knows, and never what was sent.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Introduction { .. } => "initialize",
            Self::Tools => "tools/list",
            Self::Documents => "resources/list",
            Self::Call { .. } => "tools/call",
            Self::Document { .. } => "resources/read",
            Self::Templates => "resources/templates/list",
            Self::Ping => "ping",
            Self::Nothing(_) => "none",
        }
    }
}

// A message's own members, each left as the text it was sent as.
#[derive(Deserialize)]
struct MessageIn<'a> {
    #[serde(borrow)]
    id: Option<&'a RawValue>,
    #[serde(borrow)]
    method: Option<&'a RawValue>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    result: Option<IgnoredAny>,
    error: Option<IgnoredAny>,
}

// The three parameters a message is routed or agreed by.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ParamsIn<'a> {
    #[serde(borrow)]
    protocol_version: Option<&'a RawValue>,
    #[serde(borrow)]
    name: Option<&'a RawValue>,
    #[serde(borrow)]
    uri: Option<&'a RawValue>,
}

impl ParamsIn<'_> {
    // The string a member holds, none where it holds another value.
    fn text(member: &RawValue) -> Option<String> {
        serde_json::from_str(member.get()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_read_as_far_as_it_is_routed_and_refused_in_the_protocols_words() {
        let bodies = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
            r#"{"id":"a","method":"tools/list"}"#,
            r#" {"id":3,"method":"tools/call","params":{"arguments":{"name":"Roses"},"name":"garden_\u0064ig"}}"#,
            r#"{"id":4,"method":"resources/read","params":{"uri":"windmill://garden/almanac"}}"#,
            r#"{"id":5,"method":"tools/call","params":{"name":["garden_dig"]}}"#,
            r#"{"id":6,"method":"tools/call","params":{}}"#,
            r#"{"id":7,"method":"tools/call","params":[1]}"#,
            r#"{"id":{"a":[1]},"method":"garden/dig"}"#,
            r#"{"id":9}"#,
            r#"{"method":7}"#,
        ];

        let read = bodies.map(|body| {
            let request = SentRequest::new(body.as_bytes()).unwrap().unwrap();
            (request.id().get().to_owned(), request.asked().clone())
        });

        let nothing =
            |code: i64, message: &str| Asked::Nothing(RpcError::new(code, message.to_owned()));
        let expected = [
            (
                "1",
                Asked::Introduction {
                    version: ProtocolVersion::V2025_03_26,
                },
            ),
            (r#""a""#, Asked::Tools),
            (
                "3",
                Asked::Call {
                    tool: "garden_dig".to_owned(),
                },
            ),
            (
                "4",
                Asked::Document {
                    uri: "windmill://garden/almanac".to_owned(),
                },
            ),
            ("5", nothing(-32602, "\"name\" must be a string")),
            ("6", nothing(-32602, "tools/call requires a \"name\"")),
            ("7", nothing(-32602, "\"params\" must be an object")),
            (
                r#"{"a":[1]}"#,
                nothing(-32601, "unknown method: garden/dig"),
            ),
            ("9", nothing(-32600, "\"method\" must be a string")),
            ("null", nothing(-32600, "\"method\" must be a string")),
        ]
        .map(|(id, asked)| (id.to_owned(), asked));
        assert_eq!(read, expected);
    }

    #[test]
    fn a_body_that_is_no_request_is_taken_in_silence_or_refused_by_what_it_is() {
        let bodies = [
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
            r#"[{"id":1,"method":"ping"}]"#,
            r#""ping""#,
            r#"{"id":1,"method":"ping""#,
            r#"{"id":1,"method":"ping","method":"tools/list"}"#,
            "",
        ];

        let read =
            bodies.map(|body| SentRequest::new(body.as_bytes()).map(|request| request.is_some()));

        assert_eq!(
            read,
            [
                Ok(false),
                Ok(false),
                Ok(false),
                Err(TransportRefusal::Batch),
                Err(TransportRefusal::NotAMessage("string")),
                Err(TransportRefusal::Unparsable),
                Err(TransportRefusal::Unparsable),
                Err(TransportRefusal::Unparsable),
            ]
        );
    }
}
