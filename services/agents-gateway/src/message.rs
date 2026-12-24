use std::time::Duration;

use serde::Deserialize;
use serde_json::value::RawValue;
use service_mcp::protocol::{RpcError, TransportRefusal};
use service_mcp::protocol_version::ProtocolVersion;

use crate::waits::Waits;

// What a request asks for, by which the gateway joins, passes on or answers it. Its arguments stay unparsed.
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

    // How long a service that is down is tried for. A client asks for its tools once, so they are worth a longer wait than its first word.
    pub fn patience(&self, waits: &Waits) -> Duration {
        match self {
            Self::Introduction { .. } | Self::Documents => waits.introduction(),
            Self::Tools | Self::Call { .. } | Self::Document { .. } => waits.reach(),
            Self::Templates | Self::Ping | Self::Nothing(_) => Duration::ZERO,
        }
    }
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
        let sent = [
            ("initialize", Some(r#"{"protocolVersion":"2025-03-26"}"#)),
            ("tools/list", None),
            (
                "tools/call",
                Some(r#"{"arguments":{"name":"Roses"},"name":"garden_\u0064ig"}"#),
            ),
            (
                "resources/read",
                Some(r#"{"uri":"windmill://garden/almanac"}"#),
            ),
            ("tools/call", Some(r#"{"name":["garden_dig"]}"#)),
            ("tools/call", Some("{}")),
            ("tools/call", Some("[1]")),
            ("garden/dig", None),
        ];

        let read = sent.map(|(method, params)| {
            let params = params.map(|params| serde_json::from_str(params).unwrap());
            Asked::new(method, params).unwrap()
        });

        assert_eq!(
            read,
            [
                Asked::Introduction {
                    version: ProtocolVersion::V2025_03_26,
                },
                Asked::Tools,
                Asked::Call {
                    tool: "garden_dig".to_owned(),
                },
                Asked::Document {
                    uri: "windmill://garden/almanac".to_owned(),
                },
                Asked::Nothing(RpcError::not_a_string("name")),
                Asked::Nothing(RpcError::no_tool_named()),
                Asked::Nothing(RpcError::params_no_object()),
                Asked::Nothing(RpcError::unknown_method("garden/dig")),
            ]
        );
    }
}
