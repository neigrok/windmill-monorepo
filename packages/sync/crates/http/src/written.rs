use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};

use axum::body::Body;
use bytes::{Buf, Bytes};
use http_body::{Body as HttpBody, Frame, SizeHint};

use crate::allowance::Share;
use crate::deadline::UnderWay;

// How many bytes of an answer were written out, which only its connection knows; the answer carries it in extensions.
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

// Each piece counts its written bytes and keeps the exchange under way, and the share its answer brought in extensions, until the whole body is written, not just taken.
pub struct AnswerBody {
    body: Body,
    written: Written,
    share: Option<Arc<Share>>,
    under_way: Arc<UnderWay>,
}

impl AnswerBody {
    pub fn new(
        body: Body,
        written: Written,
        share: Option<Arc<Share>>,
        under_way: UnderWay,
    ) -> Self {
        Self {
            body,
            written,
            share,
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
                _share: self.share.clone(),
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
    _share: Option<Arc<Share>>,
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use http_body_util::BodyExt;
    use sync_core::id::AccountId;
    use sync_core::limits::ByteCount;
    use sync_server::client::Client;

    use super::*;
    use crate::allowance::Allowance;
    use crate::deadline::Deadline;

    #[tokio::test]
    async fn an_answer_keeps_its_share_until_its_last_piece_is_written_or_dropped() {
        let allowance = Arc::new(Allowance::new(ByteCount::new(1_000), 2));
        let [john, jane] =
            ["John Doe", "Jane Doe"].map(|name| Client::Account(AccountId::new(name).unwrap()));
        let mut share = allowance.share(john).unwrap();
        share.hold(1_000).unwrap();
        let mut janes = allowance.share(jane).unwrap();

        let deadline = Deadline::new(Duration::from_secs(150), Duration::from_secs(60));
        let mut answer = AnswerBody::new(
            Body::from("Big plan"),
            Written::new(),
            Some(Arc::new(share)),
            Arc::new(deadline).begin(),
        );
        let piece = answer.frame().await.unwrap().unwrap();
        drop(answer);
        let while_it_is_unwritten = janes.hold(1);
        drop(piece);

        assert!(while_it_is_unwritten.is_err());
        assert_eq!(janes.hold(1), Ok(()));
    }
}
