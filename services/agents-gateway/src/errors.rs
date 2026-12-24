use std::error::Error;
use std::fmt;
use std::io;

use axum::body::Bytes;
use axum::http::header::{CONTENT_TYPE, RETRY_AFTER};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;
use service_mcp::protocol::{RpcError, TransportRefusal};
use service_mcp::tools::ToolRefusal;
use service_mcp::wire::WireText;
use service_process::environment::{ListenAddress, VariableError};
use sync_core::limits::TRANSIENT_RETRY;
use sync_http::errors::ShareRefusal;

use crate::products::{Product, Products};

// How a request that was sent on came to no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    NotReached,
    AnswerLost,
}

impl Lost {
    pub fn outcome(self) -> &'static str {
        match self {
            Self::NotReached => "not-reached",
            Self::AnswerLost => "answer-lost",
        }
    }
}

// A request its product's service gave no answer to, worded by whether it can have run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unanswered {
    title: String,
    lost: Lost,
}

impl Unanswered {
    pub fn new(product: &Product, lost: Lost) -> Self {
        Self {
            title: product.title(),
            lost,
        }
    }

    // A call is told whether it can have run, by a result that says it is an error, so that the agent reads it.
    pub fn refuse(&self, tool: &str) -> ToolRefusal {
        ToolRefusal::new(format!("{tool}: {self}"), self.lost.outcome())
    }

    // A request that changes nothing is sent again whichever way its answer was lost.
    pub fn error(&self) -> RpcError {
        let message = format!(
            "{} gave no answer. Send the same request again.",
            self.title
        );
        RpcError::new(Refused::CODE, message)
    }
}

impl fmt::Display for Unanswered {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { title, lost } = self;
        match lost {
            Lost::NotReached => write!(
                formatter,
                "{title} could not be reached, so this call did not begin and wrote nothing. Send the same call again."
            ),
            Lost::AnswerLost => write!(
                formatter,
                "{title}'s answer was lost, so this call may have run. Read the affected records before you send it again."
            ),
        }
    }
}

// Why a request is answered with no message of it: its caller, its transport, or that no service is there.
#[derive(Debug)]
pub enum Refused {
    NoBearer,
    CookieUnread,
    // A service knows no such bearer, and says so in this body.
    Unauthorized(Bytes),
    Transport(TransportRefusal),
    BrokenOff(axum::Error),
    NoneAnswered,
}

impl Refused {
    pub const CODE: i64 = -32001;

    pub fn outcome(&self) -> &'static str {
        match self {
            Self::NoBearer | Self::CookieUnread => "no-bearer",
            Self::Unauthorized(_) => "unauthorized",
            Self::Transport(_) => "transport",
            Self::BrokenOff(_) => "broken-off",
            Self::NoneAnswered => "none-answered",
        }
    }

    // A null-id JSON-RPC error of the gateway's own words.
    pub fn told(message: &str) -> Bytes {
        let error = RpcError::new(Self::CODE, message.to_owned());
        WireText::new(&error.answering(&Value::Null)).into_string().into()
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Self::NoBearer | Self::CookieUnread | Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Transport(refusal) => match StatusCode::from_u16(refusal.status()) {
                Ok(status) => status,
                Err(_) => {
                    unreachable!("a refusal is answered with a status of HTTP's: {refusal:?}")
                }
            },
            Self::BrokenOff(_) => StatusCode::BAD_REQUEST,
            Self::NoneAnswered => StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

impl From<TransportRefusal> for Refused {
    fn from(refusal: TransportRefusal) -> Self {
        Self::Transport(refusal)
    }
}

// Whichever bound it met, there is room again once what is under way ends.
impl From<ShareRefusal> for Refused {
    fn from(refusal: ShareRefusal) -> Self {
        match refusal {
            ShareRefusal::ClientExchanges { .. }
            | ShareRefusal::ClientHeld { .. }
            | ShareRefusal::DoorsHeld { .. } => Self::Transport(TransportRefusal::NoRoom),
        }
    }
}

// A null-id JSON-RPC error, a service's own where it has one, and a `503` says when to send again.
impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let status = self.status();
        let body = match self {
            Self::NoBearer => Self::told(
                "authorization required: send a personal MCP key or an OAuth token as an Authorization bearer",
            ),
            Self::CookieUnread => Self::told(
                "MCP reads no cookie: send a personal MCP key or an OAuth token as an Authorization bearer",
            ),
            Self::Unauthorized(body) => body,
            Self::Transport(refusal) => refusal.body().into_string().into(),
            Self::BrokenOff(_) => Self::told("the request's body broke off before its end"),
            Self::NoneAnswered => {
                Self::told("none of Windmill's products answers just now; retry shortly")
            }
        };

        let mut response = (status, [(CONTENT_TYPE, "application/json")], body).into_response();
        if status == StatusCode::SERVICE_UNAVAILABLE {
            let again = HeaderValue::from(TRANSIENT_RETRY.as_secs());
            response.headers_mut().insert(RETRY_AFTER, again);
        }
        response
    }
}

// What of its environment the gateway cannot start by.
#[derive(Debug)]
pub enum ConfigError {
    Variable(VariableError),
    NotServices,
    NamedTwice(String),
}

impl From<VariableError> for ConfigError {
    fn from(error: VariableError) -> Self {
        Self::Variable(error)
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Variable(error) => write!(formatter, "{error}"),
            Self::NotServices => write!(
                formatter,
                "{} is not a list of products and their services, such as \
                 garden=http://garden-internal:8081,orchard=http://orchard-internal:8083",
                Products::VARIABLE
            ),
            Self::NamedTwice(name) => {
                write!(formatter, "{} names {name} twice", Products::VARIABLE)
            }
        }
    }
}

impl Error for ConfigError {}

// Why the gateway did not start.
#[derive(Debug)]
pub enum StartError {
    Client(reqwest::Error),
    Threads(io::Error),
    Signals(io::Error),
    Bind {
        address: ListenAddress,
        error: io::Error,
    },
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Client(error) => write!(formatter, "the services cannot be asked: {error}"),
            Self::Threads(error) => write!(formatter, "no thread is had: {error}"),
            Self::Signals(error) => write!(formatter, "no signal is heard: {error}"),
            Self::Bind { address, error } => {
                write!(
                    formatter,
                    "{} is not listened at: {error}",
                    address.as_str()
                )
            }
        }
    }
}

impl Error for StartError {}
