use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::json::Json;

use crate::errors::{FrameFault, Refusal, Stopped};
use crate::given::Given;
use crate::hooks::questions::{AskedHooks, HookAnswer, HookAnswers, Hooks};
use crate::identity::{IdKind, Minted};
use crate::lineage::counted::Counted;
use crate::lineage::kept_notices::KeptNotices;
use crate::lineage::pending_work::PendingWork;
use crate::lineage::unsent_work::UnsentWork;
use crate::model::device_meta::DeviceMeta;
use crate::model::device_row::DeviceRow;
use crate::model::outbox_entry::{EndedEntry, EntryState, IntentEvent, OutboxEntry};
use crate::model::replica_meta::{ReplicaMeta, ReplicaState, Replicas};
use crate::outcome::{Decided, DecidedAnswer, Event, SignedOut, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::{Key, Table};
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// What a person chose of the work the account that leaves has not sent. A Discard is of the work it pinned; one that pins none is of the work as it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignOutChoice {
    Keep,
    Discard(Option<Counted>),
}

// The account signed in leaves the store, after its host flushed what it could. What the server may not hold is kept here for the account's return or discarded, as the person says; until they say nothing changes hands.
#[derive(Clone, Debug)]
pub struct SignOut {
    choice: Option<SignOutChoice>,
    replica_id: Option<ReplicaId>,
    hook_answers: HookAnswers,
}

impl SignOut {
    pub const NAME: &'static str = "signOut";

    pub fn new(choice: Option<SignOutChoice>, replica_id: Option<ReplicaId>) -> Self {
        Self {
            choice,
            replica_id,
            hook_answers: HookAnswers::default(),
        }
    }

    // The same sign-out with what the products answered of their device rows, so far or since.
    pub fn with_hook_answers(self, hook_answers: HookAnswers) -> Self {
        Self {
            hook_answers,
            ..self
        }
    }

    pub(crate) fn with_hook_answer(self, answer: HookAnswer) -> Self {
        let hook_answers = self.hook_answers.with(answer);
        Self {
            hook_answers,
            ..self
        }
    }

    // The same sign-out with the id its host minted for it since: the replica of nobody signed in takes it, in a store that holds none.
    pub(crate) fn with_minted(self, minted: Minted) -> Self {
        match minted {
            Minted::Replica(replica) => Self {
                replica_id: Some(replica),
                ..self
            },
            Minted::Actor(_) | Minted::ForkGuard(_) | Minted::Gesture(_) => self,
        }
    }

    // The arguments of the corpus's step: the choice where the person made one, and the work it pins. A Keep covers all of the work, whatever was counted for it.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["choice", "counted"]));
        let no_members = "a choice, what it pins, and nothing else";
        let members = members.ok_or(FrameFault::shape("args", no_members))?;

        let counted = match members.get("counted") {
            Some(counted) => {
                let counted = Counted::decode(counted);
                let no_pins =
                    FrameFault::shape("args.counted", "a list of what the question counted");
                Some(counted.ok_or(no_pins)?)
            }
            None => None,
        };
        let choice = match (members.get("choice").map(Json::as_str), counted) {
            (Some(Some("keep")), _) => Some(SignOutChoice::Keep),
            (Some(Some("discard")), counted) => Some(SignOutChoice::Discard(counted)),
            (Some(_), _) => return Err(FrameFault::shape("args.choice", "keep or discard")),
            (None, None) => None,
            (None, Some(_)) => {
                return Err(FrameFault::shape("args.counted", "the pins of a choice"));
            }
        };

        let replica_id = match given.take_replica_ids().as_slice() {
            [] => None,
            [replica] => Some(*replica),
            [_, _, ..] => {
                let one = "one replica id at most: a sign-out makes one replica";
                return Err(FrameFault::shape("args.ids", one));
            }
        };

        let sign_out = Self::new(choice, replica_id);
        Ok(sign_out.with_hook_answers(given.take_hook_answers()))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        hooks: &Hooks,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        // What the store says of itself and of each of its replicas, asked together.
        let device = DeviceMeta::find(reader, registry)?;
        let replicas = Replicas::read(reader, registry)?;
        let (Some(device), Some(replicas)) = (device, replicas) else {
            return Err(Stopped::Lacking);
        };

        // A sign-out some instance of a shared store began is that instance's to end.
        if device.sign_out().is_some() {
            return Err(Stopped::Refused(Refusal::SignOutOpen));
        }
        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        let bound = match active.state() {
            ReplicaState::Bound(_) => active,
            ReplicaState::Anon => return Err(Stopped::Refused(Refusal::SignedOut)),
            ReplicaState::Dormant(_) => unreachable!("a dormant replica is never the active one"),
        };

        // The account's whole queue and every notice it keeps, asked together.
        let queued = [KeySet::replica(Table::OutboxEntry, bound.handle())];
        let queued = Queue::read(reader, registry, &queued, &Ending::none())?;
        let notices = KeptNotices::read(reader, registry, bound.handle())?;
        let (Some(queued), Some(notices)) = (queued, notices) else {
            return Err(Stopped::Lacking);
        };

        // Every hold ends before the question, answered or not: Undo does not survive a sign-out.
        let held = queued.entries().iter().filter(|entry| entry.state() == EntryState::Held);
        let released = held.fold(StoreChange::new(), |change, entry| {
            change.with_entry(entry.local_id())
        });
        let entries: Vec<OutboxEntry> =
            queued.entries().iter().map(|entry| entry.clone().released()).collect();
        let hooks = AskedHooks::new(hooks, &self.hook_answers);
        let pending = PendingWork::read(reader, registry, hooks, bound.handle())?;
        let work = UnsentWork::new(&entries, &pending, &notices);

        // A Keep takes in whatever there is. A Discard is of the work the person was asked about, and work that came since is asked about again.
        let keeps = match &self.choice {
            Some(SignOutChoice::Keep) => Some(true),
            Some(SignOutChoice::Discard(pinned)) => {
                work.counted().is_pinned_by(pinned.as_ref()).then_some(false)
            }
            None => None,
        };
        let Some(keeps) = keeps else {
            for entry in &entries {
                batch.put(entry);
            }

            let answer = DecidedAnswer::SignedOut(SignedOut::new(false, work));
            return Ok(Decided::new().with_change(released).with_answer(answer));
        };

        // Of the device rows a Keep leaves, those a product says end with the session, as a turn that runs on a server does.
        let ending = match keeps {
            true => hooks.ending_rows(reader, registry, bound.handle())?,
            false => BTreeMap::new(),
        };
        let ending = ending.iter().flat_map(|(product, rows)| {
            let row_keys = rows.rows().keys();
            row_keys.map(|row_key| DeviceRow::key(bound.handle(), product.as_str(), row_key))
        });
        let ending: BTreeSet<Key> = ending.collect();

        // Nobody's replica is the active one from here on: the one that lay beside the account's, or a new one, whose id is asked for once every row is in.
        let anon = match (replicas.anon(), self.replica_id) {
            (Some(anon), _) => anon.clone().unpaused(),
            (None, Some(replica)) => ReplicaMeta::first(replica),
            (None, None) => return Err(Stopped::LackingIds(vec![IdKind::Replica])),
        };

        // What the server accepted it holds, so it ends either way. The rest is kept, or ends with the replica.
        let (accepted, unsent): (Vec<&OutboxEntry>, Vec<&OutboxEntry>) =
            entries.iter().partition(|entry| entry.state() == EntryState::Acked);
        let resolved = accepted.iter().filter_map(|entry| entry.ended(IntentEvent::Resolve));
        let ended: Vec<EndedEntry> = match keeps {
            true => resolved.collect(),
            false => {
                let discarded = unsent.iter();
                let discarded = discarded.filter_map(|entry| entry.ended(IntentEvent::Discard));
                resolved.chain(discarded).collect()
            }
        };

        // A Keep leaves what a person made alone, under the account's name: the unsent entries, the notices, the device rows but those that end, and the journal. All that was followed of the server goes, for the server holds it. A Discard leaves nothing.
        if keeps {
            let accepted = accepted.iter().flat_map(|entry| entry.keys());
            batch.delete(KeySet::keys(accepted.collect::<BTreeSet<Key>>()));
            batch.delete(KeySet::keys(ending));
            for table in Table::followed() {
                batch.delete(KeySet::replica(table, bound.handle()));
            }

            for entry in unsent {
                batch.put(entry);
            }
            batch.put(&bound.clone().signed_out());
        } else {
            for table in KeySet::whole_replica(bound.handle()) {
                batch.delete(table);
            }
        }
        batch.put(&anon);

        // Whoever observes the engine reads another replica from here on, so the change names what ended and nothing that is drawn.
        let changed = Event::ActiveReplicaChanged {
            previous: *bound.replica(),
            replica: *anon.replica(),
        };
        let answer = DecidedAnswer::SignedOut(SignedOut::new(true, work));
        let decided = Decided::new()
            .with_change(StoreChange::new().with_ended(&ended))
            .with_answer(answer)
            .with_events(vec![changed]);
        Ok(decided)
    }
}
