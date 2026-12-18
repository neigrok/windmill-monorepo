use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use bytes::Bytes;
use http_body_util::BodyExt;
use sync_server::client::ClientAddress;

use crate::allowance::Share;
use crate::errors::Unserved;
use crate::head::{AddressSource, Peer, RequestHead};
use crate::line::{Operation, RequestLine};

// One request from head to answer, its body unread until asked; it counts as the peer's when its edge names no address.
pub struct Exchange {
    operation: Operation,
    head: Arc<RequestHead>,
    address: ClientAddress,
    body: Body,
    line: RequestLine,
}

impl Exchange {
    pub fn new(
        operation: Operation,
        peer: Peer,
        addresses: &AddressSource,
        request: Request,
    ) -> Self {
        let (parts, body) = request.into_parts();
        let head = RequestHead::new(parts.headers);
        let head = match operation {
            Operation::Hello | Operation::Push | Operation::Pull => head,
            Operation::Live => head.with_query_schema(parts.uri.query()),
        };
        let named = addresses.address(peer, head.headers());

        Self {
            operation,
            head: Arc::new(head),
            address: named.unwrap_or(peer.address()),
            body,
            line: RequestLine::new(operation, named.is_some()),
        }
    }

    pub fn operation(&self) -> Operation {
        self.operation
    }

    pub fn head(&self) -> &Arc<RequestHead> {
        &self.head
    }

    pub fn address(&self) -> ClientAddress {
        self.address
    }

    // What its line says of it, though its connection ends before the answer is given.
    pub fn settle(&mut self, outcome: &'static str) {
        self.line.settle(outcome);
    }

    pub fn into_line(self) -> RequestLine {
        self.line
    }

    // An answer of the door's own with no body, its line written as it is given.
    pub fn answer_bare(self, status: StatusCode, outcome: &'static str) -> Response {
        let mut line = self.line;
        line.answer_bare(outcome, status.as_u16());

        let mut response = Response::new(Body::empty());
        *response.status_mut() = status;
        response
    }

    // Counted as it arrives whatever its head says, and held in the share; past its bound it is cut one byte over.
    pub async fn read_body(&mut self, share: &mut Share) -> Result<Vec<u8>, Unserved> {
        let cut = self.operation.max_bytes().get() + 1;
        let mut bytes = Vec::new();

        while let Some(frame) = self.body.frame().await {
            let Ok(data) = frame?.into_data() else {
                continue;
            };
            self.line.receive(data.len());

            let kept = data.len().min(cut - bytes.len());
            bytes.extend_from_slice(&data[..kept]);
            share.hold(bytes.capacity())?;

            if bytes.len() == cut {
                self.drain_body().await;
                break;
            }
        }
        Ok(bytes)
    }

    // Discards the rest of the body, up to its bound: an answer sent while the client still sends is lost to a reset.
    pub async fn drain_body(&mut self) {
        let mut left = self.operation.max_bytes().get();
        while left > 0 {
            let Some(Ok(frame)) = self.body.frame().await else {
                return;
            };
            let length = frame.data_ref().map_or(0, Bytes::len);
            self.line.receive(length);
            left = left.saturating_sub(length);
        }
    }
}
