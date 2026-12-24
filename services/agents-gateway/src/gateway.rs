use std::time::Instant;

use axum::body::Bytes;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use futures_util::future::try_join_all;
use serde::Serialize;
use serde_json::json;
use serde_json::value::RawValue;
use service_mcp::protocol::{Message, RpcError};
use service_mcp::tools::CallRefusal;
use service_mcp::wire::WireText;

use crate::errors::Refused;
use crate::joined::{Joined, Reply};
use crate::message::Asked;
use crate::products::Products;
use crate::relay::{Exchange, Relay};

// Every product's MCP at one address: a message is answered here, joined from what all services say, or sent on to the one it is for.
pub struct Gateway {
    products: Products,
    relay: Relay,
}

impl Gateway {
    pub const OPERATION: &str = "gateway.mcp";

    pub fn new(products: Products, relay: Relay) -> Self {
        Self { products, relay }
    }

    // One line for what is answered here; a call that was sent on has its service's.
    pub async fn answer(&self, exchange: &Exchange, body: &Bytes) -> Result<Response, Refused> {
        let began = Instant::now();
        let (id, asked) = match Message::new(body)? {
            Message::Request { id, method, params } => (id, Asked::new(&method, params)?),
            Message::Invalid { id, error } => (id, Asked::Nothing(error)),
            Message::Unanswered => return Ok(StatusCode::ACCEPTED.into_response()),
        };

        let answered = match &asked {
            Asked::Introduction { version } => {
                Ok(self.ask_all(&asked, exchange).await?.introduction(*version))
            }
            Asked::Tools => Ok(self.ask_all(&asked, exchange).await?.tools()),
            Asked::Documents => Ok(self.ask_all(&asked, exchange).await?.documents()),
            Asked::Call { tool } => match self.products.owner_of_tool(tool.as_str()) {
                Some(product) => {
                    let sent = self.relay.send(product, &asked, exchange, body).await;
                    return Ok(sent.unwrap_or_else(|unanswered| {
                        let refused = Reply::Said(unanswered.refuse(tool.as_str()).into_result());
                        AnswerOut::new(id, &Ok(refused)).into_response()
                    }));
                }
                None => Ok(Reply::Said(
                    CallRefusal::NoSuchTool.named(tool.as_str()).into_result(),
                )),
            },
            Asked::Document { uri } => match self.products.owner_of_document(uri.as_str()) {
                Some(product) => {
                    let sent = self.relay.send(product, &asked, exchange, body).await;
                    return Ok(sent.unwrap_or_else(|unanswered| {
                        AnswerOut::new(id, &Err(unanswered.error())).into_response()
                    }));
                }
                None => Err(RpcError::no_such_resource(uri.as_str())),
            },
            Asked::Templates => Ok(Reply::Said(json!({"resourceTemplates": []}))),
            Asked::Ping => Ok(Reply::Said(json!({}))),
            Asked::Nothing(error) => Err(error.clone()),
        };

        let is_refused = answered.as_ref().map_or(true, Reply::is_refusal);
        tracing::info!(
            operation = Self::OPERATION,
            method = asked.name(),
            outcome = if is_refused { "refused" } else { "ok" },
            duration_ms = began.elapsed().as_millis() as u64,
            "a message is answered at the gateway"
        );
        Ok(AnswerOut::new(id, &answered).into_response())
    }

    // All services at once: a `401` of any is the answer at once, and with none that answers there is none.
    pub async fn ask_all(&self, asked: &Asked, exchange: &Exchange) -> Result<Joined<'_>, Refused> {
        let products = self.products.all();
        let asking = products.iter().map(|product| self.relay.ask(product, asked, exchange));
        let told = try_join_all(asking).await?;

        let joined = Joined::new(products, told);
        if joined.is_silent() {
            return Err(Refused::NoneAnswered);
        }
        Ok(joined)
    }
}

// A request's answer beside the id it was sent with, its keys in the order the wire writes them.
#[derive(Serialize)]
pub struct AnswerOut<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'a RpcError>,
    id: &'a RawValue,
    jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<&'a Reply>,
}

impl<'a> AnswerOut<'a> {
    pub fn new(id: &'a RawValue, answered: &'a Result<Reply, RpcError>) -> Self {
        Self {
            error: answered.as_ref().err(),
            id,
            jsonrpc: "2.0",
            result: answered.as_ref().ok(),
        }
    }
}

impl IntoResponse for AnswerOut<'_> {
    fn into_response(self) -> Response {
        let answer = WireText::new(&self).into_string();
        ([(CONTENT_TYPE, "application/json")], answer).into_response()
    }
}
