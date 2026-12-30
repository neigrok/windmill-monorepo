use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Refusal, Stopped};
use crate::given::Given;
use crate::model::device_meta::DeviceMeta;
use crate::model::open_sign_out::SignOutPhase;
use crate::model::outbox_entry::EntryState;
use crate::model::replica_meta::Replicas;
use crate::outcome::{Decided, DecidedAnswer};
use crate::store::batch::Batch;
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::SliceReader;

// The holder of an open sign-out asks how far it has come, after each push it waited for and at the deadline: the flush is over once nothing is left to send or to hear of, or once its time is up. Its flush ended, a sign-out waits for the person's word, and what is committed since is not flushed.
#[derive(Clone, Debug)]
pub struct FlushSignOut {
    moment: ClockReading,
}

impl FlushSignOut {
    pub const NAME: &'static str = "flushSignOut";

    pub fn new(moment: ClockReading) -> Self {
        Self { moment }
    }

    // The arguments of the corpus's step, which are none: the device's clock is what its host read.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let moment = given.take_moment()?;
        let none = args.as_object().filter(|members| members.holds_only(&[]));
        none.map(|_| Self::new(moment)).ok_or(FrameFault::shape("args", "no argument"))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let device = DeviceMeta::find(reader, registry)?;
        let replicas = Replicas::read(reader, registry)?;
        let (Some(device), Some(replicas)) = (device, replicas) else {
            return Err(Stopped::Lacking);
        };

        // A sign-out somebody ended has no phase to answer.
        let Some(open) = device.sign_out().cloned() else {
            return Ok(Decided::new());
        };
        let at = |phase: SignOutPhase| {
            Ok(Decided::new().with_answer(DecidedAnswer::SignOutPhase(phase)))
        };
        if open.phase() == SignOutPhase::Decision {
            return at(SignOutPhase::Decision);
        }

        // That one entry stands in a state is all it asks, so none is read.
        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        let to_flush = [EntryState::Ready, EntryState::Sent].map(|state| {
            let standing = KeySet::standing(active.handle(), state.name());
            Selection::first(standing, 1, Direction::Ascending)
        });
        let to_flush = reader.select_all(&to_flush).ok_or(Stopped::Lacking)?;
        let nothing_left = to_flush.iter().all(|entries| entries.is_empty());
        if !nothing_left && !open.holds_sender(self.moment.wall()) {
            return at(open.phase());
        }

        batch.put(&device.with_sign_out(Some(open.at_decision())));
        at(SignOutPhase::Decision)
    }
}
