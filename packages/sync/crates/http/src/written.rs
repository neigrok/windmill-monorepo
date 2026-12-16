use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};

use axum::body::Body;
use bytes::{Buf, Bytes};
use http_body::{Body as HttpBody, Frame, SizeHint};

use crate::deadline::UnderWay;

// How many bytes of an answer have been written out, which only its connection knows. An answer carries it
// there among its extensions.
#[derive(Clone, Debug, Default)]
pub struct Written(Arc<AtomicUsize>);

impl Written {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&self, bytes: usize) {
        self.0.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn bytes(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

// An answer's body as its connection writes it. Every piece counts what is written of it, and keeps its
// exchange under way until the whole of it is, not only until the connection has taken it.
pub struct AnswerBody {
    body: Body,
    written: Written,
    under_way: Arc<UnderWay>,
}

impl AnswerBody {
    pub fn new(body: Body, written: Written, under_way: UnderWay) -> Self {
        Self {
            body,
            written,
            under_way: Arc::new(under_way),
        }
    }
}

impl HttpBody for AnswerBody {
    type Data = AnswerPiece;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<AnswerPiece>, axum::Error>>> {
        let polled = Pin::new(&mut self.body).poll_frame(context);
        polled.map_ok(|frame| {
            frame.map_data(|bytes| AnswerPiece {
                bytes,
                written: self.written.clone(),
                _under_way: Arc::clone(&self.under_way),
            })
        })
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

pub struct AnswerPiece {
    bytes: Bytes,
    written: Written,
    _under_way: Arc<UnderWay>,
}

// A connection advances a piece by what its socket took of it.
impl Buf for AnswerPiece {
    fn remaining(&self) -> usize {
        self.bytes.remaining()
    }

    fn chunk(&self) -> &[u8] {
        self.bytes.chunk()
    }

    fn advance(&mut self, count: usize) {
        self.bytes.advance(count);
        self.written.add(count);
    }
}
