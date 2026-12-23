use axum::body::{Body, Bytes};
use service_mcp::answers::AnswerRoom;
use service_mcp::protocol::TransportRefusal;
use service_mcp::wire::WireText;
use sync_http::allowance::Share;
use sync_http::errors::ShareRefusal;

use crate::product::Product;

// One request's share of the agents' room, which its answers take over from its body until the last byte has left.
pub struct AnswerShare {
    product: Product,
    share: Share,
}

impl AnswerShare {
    pub fn new(product: Product, share: Share) -> Self {
        Self { product, share }
    }

    // The answers on their way, given up with their last byte or with their connection.
    pub fn body(self, answers: WireText) -> Body {
        Body::from(Bytes::from_owner(AnswerText {
            text: answers.into_string(),
            _share: self.share,
        }))
    }
}

impl AnswerRoom for AnswerShare {
    fn hold(&mut self, bytes: usize) -> Result<(), TransportRefusal> {
        let Err(refusal) = self.share.hold(bytes) else {
            return Ok(());
        };

        let operation = self.product.operation("mcp.answer");
        let outcome = refusal.name();
        tracing::info!(operation, outcome, "an answer is not sent: {refusal}");

        Err(match refusal {
            ShareRefusal::ClientHeld { asked, bound } => TransportRefusal::CallerAnswers {
                asked: asked.get(),
                most: bound.get(),
            },
            ShareRefusal::DoorsHeld { bound, .. } if bytes > bound.get() => {
                TransportRefusal::BatchAnswers { most: bound.get() }
            }
            ShareRefusal::DoorsHeld { .. } => TransportRefusal::NoAnswerRoom,
            ShareRefusal::ClientExchanges { .. } => {
                unreachable!("a request that holds a share has its exchange")
            }
        })
    }
}

// The answers' text and the share that holds it, dropped together.
struct AnswerText {
    text: String,
    _share: Share,
}

impl AsRef<[u8]> for AnswerText {
    fn as_ref(&self) -> &[u8] {
        self.text.as_bytes()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use sync_core::id::AccountId;
    use sync_core::limits::ByteCount;
    use sync_http::allowance::Allowance;
    use sync_server::client::Client;

    use super::*;
    use crate::telemetry::CapturedLines;

    #[test]
    fn an_answer_with_no_room_is_told_by_what_takes_it() {
        let _installed = CapturedLines::new().install();
        let doors = Allowance::new(ByteCount::new(10_000), 2);
        let room = Arc::new(doors.beside(ByteCount::new(1_000), ByteCount::new(500), 4));
        let share = |name: &str| {
            let client = Client::Account(AccountId::new(name).unwrap());
            AnswerShare::new(
                Product::new("garden", 9000, 9001),
                room.share(client).unwrap(),
            )
        };

        let mut first = share("john-doe");
        let mut second = share("john-doe");
        let mut another = share("jane-doe");

        assert_eq!(
            first.hold(1_001),
            Err(TransportRefusal::BatchAnswers { most: 1_000 })
        );
        assert_eq!(first.hold(400), Ok(()));
        assert_eq!(
            second.hold(101),
            Err(TransportRefusal::CallerAnswers {
                asked: 501,
                most: 500
            })
        );
        assert_eq!(another.hold(601), Err(TransportRefusal::NoAnswerRoom));
        assert_eq!(another.hold(600), Ok(()));
    }
}
