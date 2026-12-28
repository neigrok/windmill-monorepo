use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::digest::PayloadDigest;
use sync_core::id::ScopeRef;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Stamp;

use crate::errors::Stopped;
use crate::limits::Limits;
use crate::model::outbox_entry::{EntryState, IntentEvent, OutboxEntry};
use crate::model::references::RecordName;
use crate::model::replica_meta::ReplicaMeta;
use crate::outcome::PushRequest;
use crate::queue::ending::Ending;
use crate::queue::held_back::HeldBack;
use crate::queue::value::Queue;
use crate::sender::server_answer::Refused;
use crate::sender::work::Work;
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::SliceReader;

// The entries a push is numbered from: the first ready ones, as many as a push may need, and every held, sent and acked one, which may hold some of them back. The rest of a long queue is not read.
#[derive(Debug)]
pub struct Sendable {
    queue: Queue,
    // The last ready entry read, where there may be more after it.
    horizon: Option<u64>,
}

impl Sendable {
    // How many ready entries are read at first, and by how much that grows where too many of them wait behind others.
    pub const FIRST: usize = 128;
    pub const GROWTH: usize = 4;

    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        meta: &ReplicaMeta,
        limit: usize,
    ) -> Result<Self, Stopped> {
        let standing = |state: EntryState| KeySet::standing(meta.handle(), state.name());
        let selections = [
            Selection::first(standing(EntryState::Ready), limit, Direction::Ascending),
            Selection::new(standing(EntryState::Held)),
            Selection::new(standing(EntryState::Sent)),
            Selection::new(standing(EntryState::Acked)),
        ];
        let queue = Queue::select(reader, registry, &selections, &Ending::none())?;
        let queue = queue.ok_or(Stopped::Lacking)?;

        let ready = queue.entries().iter().filter(|entry| entry.state() == EntryState::Ready);
        let ready: Vec<u64> = ready.map(OutboxEntry::commit_order).collect();
        let horizon = ready.last().copied().filter(|_| ready.len() >= limit);
        Ok(Self { queue, horizon })
    }

    pub fn queue(&self) -> &Queue {
        &self.queue
    }

    pub fn horizon(&self) -> Option<u64> {
        self.horizon
    }
}

// Whether a push was numbered whole from the entries read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Numbered {
    // The push, or none where there is nothing to send.
    Whole(Option<PushRequest>),
    // Every ready entry read was numbered or passed over, and the push has room for one after them.
    TooFewRead,
}

impl Numbered {
    // Numbers the ready entries in the order they were committed and answers the push that carries the sent ones. It passes over what is held back and stops after a command or at one held back, at an inverse whose act has yet to be answered, and where the push is full; none is numbered while a command is out. An entry that no longer fits a push alone ends refused, with what hangs on it folded into its notice.
    pub(crate) fn new(
        work: &mut Work<'_>,
        reader: &mut SliceReader<'_>,
        horizon: Option<u64>,
        limits: &Limits,
    ) -> Result<Self, Stopped> {
        let sent = work.outbox().sent();
        let command_out = sent.iter().any(|entry| entry.intent().cmd().is_some());
        if !command_out {
            let size = |intent: &Json| Canonical::new(intent).as_str().len();
            let mut intents = sent.len();
            let sizes = sent.iter().map(|entry| size(&entry.intent().to_json(entry.n())));
            let mut sent_bytes: usize = sizes.sum();
            let envelope = Self::envelope(work.meta(), Vec::new()).as_str().len();

            let guessed = Self::guessed_births(work);
            let handle = work.meta().handle().clone();
            let mut held_back = HeldBack::new(work.registry(), &handle, work.outbox(), &guessed);
            let mut stopped = false;

            for order in work.outbox().places(&[EntryState::Ready]) {
                let Some(entry) = work.outbox().entry(order).cloned() else {
                    continue;
                };
                if horizon.is_some_and(|horizon| order > horizon) {
                    break;
                }
                if entry.inverse_of().is_some() {
                    stopped = true;
                    break;
                }
                if held_back.holds(order) {
                    if entry.intent().cmd().is_some() {
                        stopped = true;
                        break;
                    }
                    continue;
                }

                let n = work.meta().next_n();
                let intent = Canonical::new(&entry.intent().to_json(Some(n)));
                let bytes = intent.as_str().len();
                if envelope + bytes > limits.push_max_bytes().get() {
                    let refused = Refused::new("too-large");
                    work.end_refused(reader, order, IntentEvent::Outgrown, &refused)?;
                    held_back = HeldBack::new(work.registry(), &handle, work.outbox(), &guessed);
                    continue;
                }

                // Between two intents stands a comma.
                let commas = intents;
                let fits = envelope + sent_bytes + commas + bytes <= limits.push_max_bytes().get();
                if intents >= limits.push_max_intents() || (intents > 0 && !fits) {
                    stopped = true;
                    break;
                }

                let numbered = entry.numbered(n, &PayloadDigest::new(&intent));
                let is_command = numbered.intent().cmd().is_some();
                work.outbox_mut().put(numbered);
                work.put_meta(work.meta().clone().with_next_n(n + 1));
                intents += 1;
                sent_bytes += bytes;
                if is_command {
                    stopped = true;
                    break;
                }
            }

            if !stopped && horizon.is_some() {
                return Ok(Self::TooFewRead);
            }
        }

        let sent = work.outbox().sent();
        let batch = &sent[..sent.len().min(limits.push_max_intents())];
        let Some(first_n) = batch.first().and_then(|entry| entry.n()) else {
            return Ok(Self::Whole(None));
        };
        let intents = batch.iter().map(|entry| entry.intent().to_json(entry.n()));
        let body = Self::envelope(work.meta(), intents.collect());
        Ok(Self::Whole(Some(PushRequest::new(
            body,
            first_n,
            batch.len(),
        ))))
    }

    // A push names the replica and the account it is bound to, and how far the device holds its results.
    fn envelope(meta: &ReplicaMeta, intents: Vec<Json>) -> Canonical {
        let binding = meta.binding();
        let account = binding.account().map(|account| Json::String(account.as_str().into()));
        let request = ObjectBuilder::new()
            .json("account", account.unwrap_or(Json::Null))
            .count("ackThrough", meta.ack_through())
            .json("intents", Json::Array(intents.into()))
            .str("replica", meta.replica().as_str());
        Canonical::new(&request.object())
    }

    // The births that joined predictions only guessed, until a pull of their scopes covers them.
    fn guessed_births(work: &Work<'_>) -> BTreeSet<(ScopeRef, RecordName, Stamp)> {
        let entries = work.outbox().entries().into_iter();
        entries.flat_map(|entry| entry.joined_births(work.registry())).collect()
    }
}
