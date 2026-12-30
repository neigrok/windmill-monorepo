use std::sync::PoisonError;

use device_account::event_post::PostFault;
use device_account::event_queue::{Event, EventBatch, EventSource};
use sync_replica_sqlite::entropy::SystemEntropy;

use crate::coach_turn::CoachTurn;
use crate::device::Device;
use crate::report::{CallName, Cause, Report};
use crate::turn::Turn;

// What happened in the app, for the product's own figures. Where the phone's file does not open there are none, and nothing else goes without.
impl Device {
    // Keeps an event until it is sent.
    pub fn record(&self, event: &Event, source: &EventSource) -> Turn {
        let call = CallName::new("events.record");
        let now = self.clock.now();
        let (is_kept, turn) = self.phone.ask(call, |phone| {
            phone.events().add(event, source, &now, &SystemEntropy)
        });

        if is_kept == Some(false) {
            return turn.with_report(Report::new(call, Cause::word("events.full")));
        }
        turn
    }

    // Keeps what a turn of a Coach told of itself since it was asked last.
    pub fn record_turn(&self, turn: &CoachTurn, source: &EventSource) -> Turn {
        let events = turn.take_events();

        events
            .iter()
            .map(|event| self.record(event, source))
            .fold(Turn::default(), Turn::followed_by)
    }

    // The batch to send now, or none until more happens or time goes by.
    pub fn next_events(&self) -> (Option<EventBatch>, Turn) {
        let now = self.clock.now();
        let mut post = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        let (batch, turn) = self.phone.ask(CallName::new("events.next"), |phone| {
            post.next(&phone.events(), &now, &SystemEntropy)
        });

        (batch.flatten(), turn)
    }

    // What the service answered to a batch, or none where no answer came.
    pub fn hear_events(&self, batch: &EventBatch, answer: Option<(u16, &[u8])>) -> Turn {
        let call = CallName::new("events.hear");
        let now = self.clock.now();
        let mut post = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        let (fault, turn) = self.phone.ask(call, |phone| {
            post.heard(&phone.events(), batch, answer, &now)
        });

        let word = match fault.flatten() {
            None => return turn,
            Some(PostFault::NotDelivered) => "events.not_delivered",
            Some(PostFault::Rejected) => "events.rejected",
        };
        turn.with_report(Report::new(call, Cause::word(word)))
    }
}
