use axum::body::{Body, Bytes};
use serde::Serialize;
use service_mcp::wire::WireText;
use sync_http::allowance::Share;
use sync_http::errors::ShareRefusal;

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
