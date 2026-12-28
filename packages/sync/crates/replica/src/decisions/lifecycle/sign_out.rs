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
use crate::model::device_meta::{CleanupOwed, CleanupToken};
use crate::model::device_row::DeviceRow;
use crate::model::open_sign_out::{HolderName, OpenSignOut};
use crate::model::outbox_entry::{EndedEntry, EntryState, IntentEvent, OutboxEntry};
use crate::model::replica_meta::{ReplicaMeta, ReplicaState, Replicas};
use crate::model::session::KnownSession;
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
    // The instance that began the open sign-out this one finishes; none where none was begun.
    holder: Option<HolderName>,
    // What the finish leaves the host to clear, by its token.
    cleanup: Option<CleanupToken>,
    // The session the store knew as the person was asked; none for a host that keeps none.
    known_session: Option<KnownSession>,
    replica_id: Option<ReplicaId>,
    hook_answers: HookAnswers,
}

impl SignOut {
    pub const NAME: &'static str = "signOut";

    pub fn new(choice: Option<SignOutChoice>, replica_id: Option<ReplicaId>) -> Self {
        Self {
            choice,
            holder: None,
            cleanup: None,
            known_session: None,
            replica_id,
            hook_answers: HookAnswers::default(),
        }
    }

    // The question and the finish of a sign-out its host began for this instance.
    pub fn begun_by(self, holder: HolderName) -> Self {
        Self {
            holder: Some(holder),
            ..self
        }
    }

    pub fn owing_cleanup(self, token: CleanupToken) -> Self {
        Self {
            cleanup: Some(token),
            ..self
        }
    }

    // The same sign-out, of the session the store knew as it began: it leaves a store that has heard of another since as it stands.
    pub fn knowing(self, session: KnownSession) -> Self {
        Self {
            known_session: Some(session),
            ..self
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

    // The arguments of the corpus's step: the choice where the person made one, and the work it pins, then the holder of a sign-out that was begun, the cleanup's token and the session known. A Keep covers all of the work, whatever was counted for it.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let names = ["choice", "cleanup", "counted", "holder", "knownSession"];
        let members = args.as_object().filter(|args| args.holds_only(&names));
        let no_members =
            "a choice, what it pins, a holder, a cleanup, a known session, and nothing else";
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

        let text = |member: &str, place: &'static str, expected: &'static str| {
            let text = members.get(member).map(Json::as_str);
            text.map(|text| text.ok_or(FrameFault::shape(place, expected))).transpose()
        };
        let holder = text("holder", "args.holder", "a holder's name")?;
        let cleanup = text("cleanup", "args.cleanup", "a cleanup's token")?;
        let known_session = match members.get("knownSession") {
            Some(known) => {
                let known = KnownSession::decode(known);
                let no_session = FrameFault::shape("args.knownSession", "a session's id, or null");
                Some(known.ok_or(no_session)?)
            }
            None => None,
        };

        let sign_out = Self {
            holder: holder.map(HolderName::new),
            cleanup: cleanup.map(CleanupToken::new),
            known_session,
            ..Self::new(choice, replica_id)
        };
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

        // A sign-out some instance of a shared store began is that instance's to finish, while nobody cancelled it.
        let open = device.sign_out().cloned();
        match (open.as_ref().map(OpenSignOut::holder), &self.holder) {
            (Some(open), Some(named)) if open == named => {}
            (None, None) => {}
            (Some(_), Some(_) | None) => return Err(Stopped::Refused(Refusal::SignOutOpen)),
            (None, Some(_)) => return Err(Stopped::Refused(Refusal::SignOutEnded)),
        }

        // A page asked its person and signed out of a session the store knows no longer: another's work is not what they answered for.
        if self.known_session.as_ref().is_some_and(|known| !device.knows(known)) {
            return Ok(Decided::new().with_answer(DecidedAnswer::SignOutOvertaken));
        }
        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        let (bound, account) = match active.state() {
            ReplicaState::Bound(account) => (active, account),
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

            // The question ends the flush, or what it counts could be sent behind the person's back.
            batch.put(&device.with_sign_out(open.map(OpenSignOut::at_decision)));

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

        // The store's own record: the sign-out is over, the session of the account that left is owed its end, and its host is told what to clear until it says it did.
        let let_go: Vec<ReplicaId> = match keeps {
            true => Vec::new(),
            false => vec![*bound.replica()],
        };
        let device = device.with_sign_out(None).owing_session_end(account).letting_go(&let_go);
        let owed = self.cleanup.clone().map(|token| CleanupOwed::new(account.clone(), token));
        batch.put(&match owed {
            Some(owed) => device.with_cleanup_owed(Some(owed)),
            None => device,
        });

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
