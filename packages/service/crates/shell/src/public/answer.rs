use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::http::HeaderMap;
use serde::Serialize;
use service_mcp::wire::WireText;
use sync_http::allowance::{Allowance, Share};
use sync_http::errors::ShareRefusal;
use sync_http::head::{AddressSource, Peer};
use sync_server::client::Client;

// A room for the answers of routes that ask for nobody, shared out by the address each request comes from.
pub struct AddressRoom {
    allowance: Arc<Allowance>,
    addresses: AddressSource,
}

impl AddressRoom {
    pub fn new(allowance: Arc<Allowance>, addresses: AddressSource) -> Self {
        Self {
            allowance,
            addresses,
        }
    }

    // One request's share, holding nothing yet. A request with no address of its own is the peer's.
    pub fn share(&self, peer: Peer, headers: &HeaderMap) -> Result<Share, ShareRefusal> {
        let address = self.addresses.address(peer, headers).unwrap_or(peer.address());
        self.allowance.share(Client::Address(address))
    }
}

// An answer's text and the share it is counted in, given back together with its last byte or with its connection.
pub struct HeldAnswer {
    text: String,
    _share: Share,
}

impl HeldAnswer {
    // For an answer its share holds already.
    pub fn new(text: WireText, share: Share) -> Self {
        Self {
            text: text.into_string(),
            _share: share,
        }
    }

    // Counted and held before it is written, so an answer with no room is never in memory.
    pub fn written<T: Serialize>(answer: &T, mut share: Share) -> Result<Self, ShareRefusal> {
        share.hold(WireText::length(answer))?;

        Ok(Self::new(WireText::new(answer), share))
    }

    pub fn into_body(self) -> Body {
        Body::from(Bytes::from_owner(self))
    }
}

impl AsRef<[u8]> for HeldAnswer {
    fn as_ref(&self) -> &[u8] {
        self.text.as_bytes()
    }
}
