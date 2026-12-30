use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, GestureId, RecordId, ReplicaId, ScopeRef};
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_core::order_key::{ListMember, OrderKey};
use sync_core::stamp::Stamp;

use crate::account_change::standing::StoreStanding;
use crate::errors::{BodyError, Refusal, Stopped};
use crate::hooks::questions::Question;
use crate::identity::IdKind;
use crate::instance::actor::EngineActor;
use crate::instance::live::LiveFrame;
use crate::instance::open::OpenScope;
use crate::instance::puller::PageOutcome;
use crate::instance::sender::{RegistryStop, ServerAsk};
use crate::instance::value::Instance;
use crate::lineage::signed_out_work::{RecordCount, SignedOutWork};
use crate::lineage::unsent_work::UnsentWork;
use crate::model::device::Device;
use crate::model::device_meta::{CleanupOwed, ForkGuard};
use crate::model::device_row::DeviceRow;
use crate::model::head::Head;
use crate::model::inverse_request::InverseRequest;
use crate::model::open_sign_out::SignOutPhase;
use crate::model::outbox_entry::{EndedEntry, LocalId};
use crate::model::references::RecordName;
use crate::model::replica_meta::Binding;
use crate::model::scope_records::SpentId;
use crate::model::unread_scopes::UnreadScopes;
use crate::queries::due::Due;
use crate::queries::freshness::Freshness;
use crate::queries::notices::Notices;
use crate::queries::queued_commands::QueuedCommands;
use crate::queries::room::Room;
use crate::queries::unsent_writes::UnsentWrites;
use crate::store::batch::StoreWrite;
use crate::store::key::Key;
use crate::store::selection::Selection;
use crate::store::slice::Slice;
use crate::views::named_records::NamedRecords;
use crate::views::pulled_scope::PulledScope;
use crate::views::subscription_set::SubscriptionSet;
use crate::views::undo_offers::UndoOffers;
use crate::views::view::View;

// What one evaluation of a decision answers.
#[derive(Debug, PartialEq)]
pub enum Decision {
    // Boxed: it is by far the largest of the five, and a decision is handed on by value.
    Decided(Box<Decided>),
    // What the evaluation could not go on without, and the slice it read, which goes back with the answers added.
    Lacks(Lacks, Slice),
    Refused(Refusal),
    // Scopes that hold a body no decision reads and the server gives again. Nothing is written: they are to be forgotten, in a turn of its own, and the same call comes again after it.
    Forgets(UnreadScopes),
    // A stored body no decision goes on past: its table and why, and nothing of the body. Nothing is written.
    Corrupt(BodyError),
}

// Everything a decision wants done. Its writes were held against the slice it read, which went with them.
#[derive(Debug, PartialEq)]
pub struct Decided {
    writes: Vec<StoreWrite>,
    change: StoreChange,
    arrived: Vec<ScopeRef>,
    answer: Option<DecidedAnswer>,
    instance: Option<Instance>,
    next: Next,
    events: Vec<Event>,
    telemetry: Vec<Telemetry>,
}

impl Decided {
    // A decision that wants nothing done, which each `with_` adds to.
    pub(crate) fn new() -> Self {
        Self {
            writes: Vec::new(),
            change: StoreChange::new(),
            arrived: Vec::new(),
            answer: None,
            instance: None,
            next: Next::new(),
            events: Vec::new(),
            telemetry: Vec::new(),
        }
    }

    pub(crate) fn with_writes(self, writes: Vec<StoreWrite>) -> Self {
        Self { writes, ..self }
    }

    pub(crate) fn with_change(self, change: StoreChange) -> Self {
        Self { change, ..self }
    }

    pub(crate) fn with_arrived(self, arrived: Vec<ScopeRef>) -> Self {
        Self { arrived, ..self }
    }

    pub(crate) fn with_answer(self, answer: DecidedAnswer) -> Self {
        Self {
            answer: Some(answer),
            ..self
        }
    }

    pub(crate) fn with_instance(self, instance: Instance) -> Self {
        Self {
            instance: Some(instance),
            ..self
        }
    }

    pub(crate) fn with_next(self, next: Next) -> Self {
        Self { next, ..self }
    }

    // What the instance it answers says of the puller and of the socket; nothing of one that answers none.
    pub(crate) fn with_standing(self) -> Self {
        let next = match &self.instance {
            Some(instance) => self.next.clone().with_standing(instance),
            None => self.next.clone(),
        };
        Self { next, ..self }
    }

    pub(crate) fn with_events(self, events: Vec<Event>) -> Self {
        Self { events, ..self }
    }

    pub(crate) fn with_telemetry(self, telemetry: Vec<Telemetry>) -> Self {
        Self { telemetry, ..self }
    }

    // What a store that held the slice has to apply, in order.
    pub fn writes(&self) -> &[StoreWrite] {
        &self.writes
    }

    // What the writes move in the active replica, which its host tells its observers and its other tabs once they are in; none where they move nothing a view shows.
    pub fn change(&self) -> Option<&StoreChange> {
        Some(&self.change).filter(|change| !change.is_empty())
    }

    // The scopes of which it moved whether all of them is here: a first pull that ended, whose last page may have brought no record, so that no change says so, and an end that was learned of or is no longer known. It is for a host of this library: the corpus lists none, and the door leaves it out.
    pub fn arrived(&self) -> &[ScopeRef] {
        &self.arrived
    }

    // What its request answers whoever asked; none where the request answers nothing.
    pub fn answer(&self) -> Option<&DecidedAnswer> {
        self.answer.as_ref()
    }

    // The instance to adopt once the writes are in; none where the request took none and made none.
    pub fn instance(&self) -> Option<&Instance> {
        self.instance.as_ref()
    }

    pub fn next(&self) -> &Next {
        &self.next
    }

    // What the host tells whoever observes the engine once the writes are in, in order.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    // What the host reports of the decision to whoever runs the service once the writes are in, in order.
    pub fn telemetry(&self) -> &[Telemetry] {
        &self.telemetry
    }

    // Whether nobody's replica became an account's where it stands. It is the active one still, so no event says so.
    pub fn binds_active_replica(&self) -> bool {
        matches!(&self.answer, Some(DecidedAnswer::SignedIn(signed_in)) if signed_in.is_complete())
    }

    // Whether another replica is the active one from here on, which shows other records under every name.
    pub fn replaces_active_replica(&self) -> bool {
        self.events.iter().any(|event| match event {
            Event::ActiveReplicaChanged { .. } => true,
        })
    }
}

// What a decision moved in the active replica, by names alone and without what it wrote: for a host that keeps it longer than the turn, to tell whether an answer from before is old.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    change: StoreChange,
    arrived: Vec<ScopeRef>,
    is_bound: bool,
    is_replaced: bool,
}

impl Moved {
    pub fn new(decided: &Decided) -> Self {
        Self {
            change: decided.change.clone(),
            arrived: decided.arrived.clone(),
            is_bound: decided.binds_active_replica(),
            is_replaced: decided.replaces_active_replica(),
        }
    }

    pub fn change(&self) -> &StoreChange {
        &self.change
    }

    // The scopes of which it moved whether all of them is here.
    pub fn arrived(&self) -> &[ScopeRef] {
        &self.arrived
    }

    // Whether nobody's replica became an account's where it stands.
    pub fn is_bound(&self) -> bool {
        self.is_bound
    }

    // Whether another replica took its place.
    pub fn is_replaced(&self) -> bool {
        self.is_replaced
    }
}

// What a decision tells whoever observes the engine, of a closed list: so far that the active replica has another id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    // `activeReplica()` answers `replica` where it answered `previous`.
    ActiveReplicaChanged {
        previous: ReplicaId,
        replica: ReplicaId,
    },
}

impl Event {
    // The event as the corpus names it. It holds ids and nothing of a person's.
    pub fn canonical(&self) -> Canonical {
        match self {
            Self::ActiveReplicaChanged { previous, replica } => {
                let event = ObjectBuilder::new()
                    .str("event", "activeReplicaChanged")
                    .str("previous", previous.as_str())
                    .str("replica", replica.as_str());
                Canonical::new(&event.object())
            }
        }
    }
}

// What a decision reports to whoever runs the service, of a closed list. A word of it holds labels and counts: nothing a person wrote, and no id, which would lead to one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Telemetry {
    // An undo or a redo that waited for the server's answers, or for entries that ended without one, has them all: so many of its operations were applied, and so many skipped.
    InverseSettled { applied: u64, skipped: u64 },
    // The browser cleared the store and left its session signed in.
    StoreCleared,
    // The server could not read a push, or answered one with a receipt that does not hold together.
    PushMalformed,
    // An entry was refused whose origin's notice is gone, so it has one of its own.
    OrphanOriginGone,
    // The rows of a scope are not the server's, by their digest: the kind of the scope, and where the two were held together.
    DigestMismatch { kind: &'static str, seq: u64 },
    // A table held a body that does not decode, whose scope was forgotten.
    Undecodable { table: &'static str },
}

impl Telemetry {
    // A word for each request that settled, in their order.
    pub(crate) fn settled(requests: &[&InverseRequest]) -> Vec<Self> {
        let counts = requests.iter().filter_map(|request| request.settled_counts());
        counts.map(|(applied, skipped)| Self::InverseSettled { applied, skipped }).collect()
    }

    pub fn canonical(&self) -> Canonical {
        let word = match self {
            Self::InverseSettled { applied, skipped } => ObjectBuilder::new()
                .str("event", "sync-inverse")
                .str("outcome", "settled")
                .count("applied", *applied)
                .count("skipped", *skipped),
            Self::StoreCleared => ObjectBuilder::new().str("event", "sync-store-cleared"),
            Self::PushMalformed => ObjectBuilder::new().str("event", "sync-push-malformed"),
            Self::DigestMismatch { kind, seq } => ObjectBuilder::new()
                .str("event", "sync-digest-mismatch")
                .str("kind", kind)
                .count("seq", *seq),
            Self::Undecodable { table } => {
                ObjectBuilder::new().str("event", "sync-undecodable").str("table", table)
            }
            Self::OrphanOriginGone => ObjectBuilder::new().str("event", "sync-orphan-origin-gone"),
        };
        Canonical::new(&word.object())
    }
}

// What a decision moves in the active replica, named and never carried: whoever observes a scope reads again the records it names there. A record is named where what is drawn of it may differ, a device row by its product and key, an entry where it came into the queue or stands there changed, an entry that left it as the corpus lists one, and a notice by its scope. What moves in another replica is not named, as no view shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoreChange {
    records: Vec<(ScopeRef, BTreeSet<RecordName>)>,
    scopes: Vec<ScopeRef>,
    rows: BTreeMap<Box<str>, BTreeSet<Box<str>>>,
    entries: Vec<LocalId>,
    ended: Vec<EndedEntry>,
    notices: Vec<ScopeRef>,
}

impl StoreChange {
    // A change that names nothing, which each `with_` adds to.
    pub(crate) fn new() -> Self {
        Self {
            records: Vec::new(),
            scopes: Vec::new(),
            rows: BTreeMap::new(),
            entries: Vec::new(),
            ended: Vec::new(),
            notices: Vec::new(),
        }
    }

    pub(crate) fn with_record(mut self, scope: &ScopeRef, name: &RecordName) -> Self {
        if self.scopes.contains(scope) {
            return self;
        }
        let named = self.records.iter_mut().find(|(named, _)| named == scope);
        match named {
            Some((_, records)) => {
                records.insert(name.clone());
            }
            None => self.records.push((scope.clone(), BTreeSet::from([name.clone()]))),
        }
        self
    }

    // Every record of a scope may be drawn otherwise, each it held before and each it holds now.
    pub(crate) fn with_scope(mut self, scope: &ScopeRef) -> Self {
        self.records.retain(|(named, _)| named != scope);
        if !self.scopes.contains(scope) {
            self.scopes.push(scope.clone());
        }
        self
    }

    pub(crate) fn with_row(mut self, product: &str, row_key: &str) -> Self {
        self.rows.entry(product.into()).or_default().insert(row_key.into());
        self
    }

    pub(crate) fn with_entry(mut self, local_id: &LocalId) -> Self {
        if !self.entries.contains(local_id) {
            self.entries.push(local_id.clone());
        }
        self
    }

    pub(crate) fn with_ended(mut self, ended: &[EndedEntry]) -> Self {
        self.ended.extend_from_slice(ended);
        self
    }

    pub(crate) fn with_notice(mut self, scope: &ScopeRef) -> Self {
        if !self.notices.contains(scope) {
            self.notices.push(scope.clone());
        }
        self
    }

    // What two decisions of one act moved, the one after the other.
    pub(crate) fn joined(self, later: Self) -> Self {
        let mut joined = self.with_ended(&later.ended);
        for (scope, names) in &later.records {
            joined = names.iter().fold(joined, |joined, name| joined.with_record(scope, name));
        }
        for (product, row_keys) in &later.rows {
            joined = row_keys.iter().fold(joined, |joined, key| joined.with_row(product, key));
        }
        joined = later.scopes.iter().fold(joined, Self::with_scope);
        joined = later.entries.iter().fold(joined, Self::with_entry);
        later.notices.iter().fold(joined, Self::with_notice)
    }

    // Each scope in which what is drawn of a record may differ, with those records by their names; a scope stands once, in the order the decision came to them.
    pub fn records(&self) -> &[(ScopeRef, BTreeSet<RecordName>)] {
        &self.records
    }

    // The scopes that were replaced whole, or forgotten, of which no record is named: whoever observes one reads it anew.
    pub fn scopes(&self) -> &[ScopeRef] {
        &self.scopes
    }

    // The keys of the device rows that were written or deleted, by their product.
    pub fn rows(&self) -> &BTreeMap<Box<str>, BTreeSet<Box<str>>> {
        &self.rows
    }

    // The entries that came into the queue or stand there changed.
    pub fn entries(&self) -> &[LocalId] {
        &self.entries
    }

    // The entries that left the queue, in the order they ended.
    pub fn ended(&self) -> &[EndedEntry] {
        &self.ended
    }

    // The scope of each notice that was written.
    pub fn notices(&self) -> &[ScopeRef] {
        &self.notices
    }

    // Whether it names nothing: a host then tells nobody.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
            && self.scopes.is_empty()
            && self.rows.is_empty()
            && self.entries.is_empty()
            && self.ended.is_empty()
            && self.notices.is_empty()
    }

    // The change as it leaves the library: names and nothing a record holds.
    pub fn canonical(&self) -> Canonical {
        let scopes = self.records.iter().map(|(scope, records)| {
            let records = records.iter().map(|name| {
                let record =
                    ObjectBuilder::new().str("t", name.type_name()).json("id", name.id().to_json());
                record.object()
            });
            ObjectBuilder::new()
                .str("scope", &scope.to_string())
                .json("records", Json::Array(records.collect()))
                .object()
        });
        let whole = self
            .scopes
            .iter()
            .map(|scope| ObjectBuilder::new().str("scope", &scope.to_string()).object());
        let rows = self.rows.iter().map(|(product, row_keys)| {
            let row_keys = row_keys.iter().map(|row_key| Json::String(row_key.clone()));
            ObjectBuilder::new()
                .str("product", product)
                .json("keys", Json::Array(row_keys.collect()))
                .object()
        });
        let entries = self.entries.iter().map(|local_id| Json::String(local_id.text().into()));
        let ended = self.ended.iter().map(EndedEntry::to_json);
        let notices = self.notices.iter().map(|scope| Json::String(scope.to_string().into()));

        let change = ObjectBuilder::new()
            .json("scopes", Json::Array(scopes.chain(whole).collect()))
            .json("rows", Json::Array(rows.collect()))
            .json("entries", Json::Array(entries.collect()))
            .json("ended", Json::Array(ended.collect()))
            .json("notices", Json::Array(notices.collect()));
        Canonical::new(&change.object())
    }
}

// What a decision answers whoever asked for it, of a closed list, each as the corpus's step of its request answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecidedAnswer {
    // The scope a subscribe named is known gone, which is final: it is held open and never pulled.
    Gone,
    Commit(CommitAnswer),
    Act(ActAnswer),
    Started(EngineStarted),
    SignedIn(SignedIn),
    SignedOut(SignedOut),
    // A sign-in for a session the store holds no longer, which bound nothing: another was heard of since, or the person ended that one here.
    SignInSuperseded,
    // A sign-out finished for a session the store knows no longer, which changed nothing.
    SignOutOvertaken,
    // How far the open sign-out has come.
    SignOutPhase(SignOutPhase),
    // The account whose sign-in was turned away from, whose credential its host deletes.
    SignInCancelled(AccountId),
    // Whether the active replica holds each notice a dismissal named, in the order it named them: one it holds is left dismissed, and one it does not hold or does not decode is left alone, which is no failure.
    Dismissed(Vec<bool>),
    // What was asked was done, or nothing was: whether a release found its entry held and an undo every entry of its gesture, whether a read of the session was heard, and whether a cancel or a cleared cleanup found what it ends.
    Done(bool),
    // The body of a push its host sends; none where nothing is to be sent, or nothing may be now.
    Push(Option<PushRequest>),
    PushTaken(PushTaken),
    // The body of a pull its host sends; none where nothing is to be pulled, or nothing may be now.
    Pull(Option<Canonical>),
    Pulled(PullTaken),
    Frame(FrameTaken),
    Greeted(Greeting),
}

// What one push asks of its server: the bytes of its body, the number of its first entry and how many it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushRequest {
    body: Canonical,
    first_n: u64,
    count: usize,
}

impl PushRequest {
    pub(crate) fn new(body: Canonical, first_n: u64, count: usize) -> Self {
        Self {
            body,
            first_n,
            count,
        }
    }

    pub fn body(&self) -> &Canonical {
        &self.body
    }

    pub fn first_n(&self) -> u64 {
        self.first_n
    }

    pub fn count(&self) -> usize {
        self.count
    }
}

// How the answer to a push was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushTaken {
    // For all it says.
    Whole,
    // It was too much for the server: the next push holds no more entries than this.
    Halved(usize),
    // The server takes no request of this build any more.
    Upgrade,
}

// How far the answer to a pull was taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullTaken {
    // What became of each page it brought, in the answer's order, as far as the turns so far went.
    Pages(Vec<(ScopeRef, PageOutcome)>),
    // It was asked for another replica than the active one, and nothing of it is taken.
    OfAnother,
    // The server takes no request of this build any more.
    Upgrade,
}

impl PullTaken {
    pub fn to_json(&self) -> Json {
        match self {
            Self::Pages(outcomes) => {
                let outcomes = outcomes.iter().map(|(scope, outcome)| {
                    let page = ObjectBuilder::new().str("outcome", outcome.name());
                    page.str("scope", &scope.to_string()).object()
                });
                Json::Array(outcomes.collect())
            }
            Self::OfAnother => Json::Null,
            Self::Upgrade => ObjectBuilder::new().str("stopped", "upgrade").object(),
        }
    }
}

// What became of one message of the live socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameTaken {
    Applied,
    // A word this build does not know, or the end of a scope the replica knows better of.
    Ignored,
    // It tells of a scope the replica follows no more, or came over a socket opened under another binding.
    Outside,
    Gone,
    NotFound,
    // What it tells is brought by a pull of its scope, which is due.
    Pull,
    // It was served to anyone but the replica's account, which is taken for signed out.
    Paused,
}

impl FrameTaken {
    pub fn name(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Ignored => "ignored",
            Self::Outside => "outside",
            Self::Gone => "gone",
            Self::NotFound => "not-found",
            Self::Pull => "pull",
            Self::Paused => "paused",
        }
    }
}

// Whether a hello leaves the store free to ask on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Greeting {
    Heard,
    // The server takes no request of this build any more.
    Upgrade,
    // The server serves another product's registry, or names none.
    Registry(RegistryStop),
}

impl Greeting {
    // The corpus's form of the step's answer.
    pub fn to_json(&self) -> Json {
        match self {
            Self::Heard => Json::Null,
            Self::Upgrade => ObjectBuilder::new().str("stopped", "upgrade").object(),
            Self::Registry(stop) => stop.to_json(),
        }
    }
}

impl DecidedAnswer {
    pub fn canonical(&self) -> Canonical {
        match self {
            Self::Gone => Canonical::new(&Json::String("gone".into())),
            Self::Commit(answer) => answer.canonical(),
            Self::Act(answer) => answer.canonical(),
            Self::Started(started) => started.canonical(),
            Self::SignedIn(signed_in) => signed_in.canonical(),
            Self::SignedOut(signed_out) => signed_out.canonical(),
            Self::SignInSuperseded => {
                let superseded = ObjectBuilder::new().bool("complete", false);
                Canonical::new(&superseded.bool("superseded", true).object())
            }
            Self::SignOutOvertaken => {
                Canonical::new(&ObjectBuilder::new().bool("complete", false).object())
            }
            Self::SignOutPhase(phase) => Canonical::new(&Json::String(phase.name().into())),
            Self::SignInCancelled(account) => {
                let cancelled = ObjectBuilder::new().str("credential", account.as_str());
                Canonical::new(&cancelled.object())
            }
            // What the corpus's step answers of its one notice, for each.
            Self::Dismissed(held) => {
                let held = held.iter().map(|held| Json::Bool(*held));
                Canonical::new(&Json::Array(held.collect()))
            }
            Self::Done(done) => Canonical::new(&Json::Bool(*done)),
            Self::Push(Some(request)) => request.body().clone(),
            Self::Pull(Some(body)) => body.clone(),
            Self::Pull(None) => Canonical::new(&Json::Null),
            Self::Pulled(taken) => Canonical::new(&taken.to_json()),
            Self::Frame(taken) => Canonical::new(&Json::String(taken.name().into())),
            Self::Push(None) | Self::PushTaken(PushTaken::Whole) => Canonical::new(&Json::Null),
            Self::PushTaken(PushTaken::Halved(limit)) => {
                Canonical::new(&ObjectBuilder::new().count("limit", *limit as u64).object())
            }
            Self::PushTaken(PushTaken::Upgrade) => Canonical::new(&Greeting::Upgrade.to_json()),
            Self::Greeted(greeting) => Canonical::new(&greeting.to_json()),
        }
    }
}

// What an engine start answers: the actor its instance took, whether the fork guard re-identified every replica, and the account of a sign-in left incomplete, which its host resumes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineStarted {
    actor: EngineActor,
    reidentified: bool,
    pending_sign_in: Option<AccountId>,
}

impl EngineStarted {
    pub(crate) fn new(
        actor: EngineActor,
        reidentified: bool,
        pending_sign_in: Option<AccountId>,
    ) -> Self {
        Self {
            actor,
            reidentified,
            pending_sign_in,
        }
    }

    pub fn actor(&self) -> &EngineActor {
        &self.actor
    }

    pub fn reidentified(&self) -> bool {
        self.reidentified
    }

    pub fn pending_sign_in(&self) -> Option<&AccountId> {
        self.pending_sign_in.as_ref()
    }

    // The corpus's form of the step's answer.
    pub fn canonical(&self) -> Canonical {
        let started = ObjectBuilder::new()
            .str("actor", self.actor.as_str())
            .bool("reidentified", self.reidentified);
        let started = match &self.pending_sign_in {
            Some(account) => {
                let pending = ObjectBuilder::new().str("account", account.as_str());
                started.json("pendingSignIn", pending.object())
            }
            None => started,
        };

        Canonical::new(&started.object())
    }
}

// What a sign-in answers: whether it completed, and the questions it had, one for each product: those to put to the person where it waits, and those that were answered where it completed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIn {
    complete: bool,
    due: Vec<SignedOutWork>,
}

impl SignedIn {
    pub(crate) fn complete(due: Vec<SignedOutWork>) -> Self {
        Self {
            complete: true,
            due,
        }
    }

    pub(crate) fn waiting(due: Vec<SignedOutWork>) -> Self {
        Self {
            complete: false,
            due,
        }
    }

    pub fn is_complete(&self) -> bool {
        self.complete
    }

    pub fn due(&self) -> &[SignedOutWork] {
        &self.due
    }

    // The corpus's form of the step's answer.
    pub fn canonical(&self) -> Canonical {
        let due = self.due.iter().map(SignedOutWork::to_json);
        let answer = ObjectBuilder::new()
            .bool("complete", self.complete)
            .json("due", Json::Array(due.collect()));
        Canonical::new(&answer.object())
    }
}

// What a sign-out answers: whether it finished, and the work it asked of, which a later answer pins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedOut {
    complete: bool,
    work: UnsentWork,
}

impl SignedOut {
    pub(crate) fn new(complete: bool, work: UnsentWork) -> Self {
        Self { complete, work }
    }

    pub fn is_complete(&self) -> bool {
        self.complete
    }

    pub fn work(&self) -> &UnsentWork {
        &self.work
    }

    // The corpus's form of the step's answer.
    pub fn canonical(&self) -> Canonical {
        let answer = ObjectBuilder::new().bool("complete", self.complete);
        Canonical::new(&self.work.members(answer).object())
    }
}

// What a commit answers: the receipt of a gesture it wrote, or the law's local refusal, which is a result and no failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitAnswer {
    // The entries the gesture was enqueued as, in order, none where it wrote nothing, the id of the record each change names, one it left to its type among them, the gestures it retired and those it superseded, each list in the order they were committed, and its stamp.
    Committed {
        ids: Vec<RecordId>,
        local_ids: Vec<LocalId>,
        retired: Vec<GestureId>,
        superseded: Vec<GestureId>,
        stamp: Stamp,
    },
    Refused(LocalRefusal),
}

impl CommitAnswer {
    // The corpus's form of a commit's answer, which names no record. `retired` is always there, and `superseded` only where the gesture superseded any.
    pub fn canonical(&self) -> Canonical {
        let answer = match self {
            Self::Committed {
                ids: _,
                local_ids,
                retired,
                superseded,
                stamp,
            } => {
                let local_ids = local_ids.iter().map(|id| Json::String(id.text().into()));
                let gestures = |gestures: &[GestureId]| {
                    let ids = gestures.iter().map(|gesture| Json::String(gesture.as_str().into()));
                    Json::Array(ids.collect())
                };
                let answer = ObjectBuilder::new()
                    .json("localIds", Json::Array(local_ids.collect()))
                    .json("retired", gestures(retired))
                    .json("stamp", stamp.to_json());

                match superseded.is_empty() {
                    true => answer,
                    false => answer.json("superseded", gestures(superseded)),
                }
            }
            Self::Refused(refusal) => {
                let refused = ObjectBuilder::new().str("refused", refusal.code());
                match refusal.detail() {
                    Some(detail) => refused.json("detail", detail),
                    None => refused,
                }
            }
        };
        Canonical::new(&answer.object())
    }
}

// What an act answers: the receipt of what its segments wrote, or the local refusal of the segment that met one, after which none of them wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActAnswer {
    Committed(ActReceipt),
    Refused(ActRefusal),
}

impl ActAnswer {
    pub fn canonical(&self) -> Canonical {
        match self {
            Self::Committed(receipt) => receipt.canonical(),
            Self::Refused(refusal) => refusal.canonical(),
        }
    }
}

// The receipt of an act: its one gesture, what each segment wrote, the gestures the segments retired and superseded, each once, and the end of its hold on the device's own clock where it holds an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActReceipt {
    gesture_id: GestureId,
    segments: Vec<SegmentReceipt>,
    retired: Vec<GestureId>,
    superseded: Vec<GestureId>,
    release_at: Option<u64>,
}

impl ActReceipt {
    pub(crate) fn new(
        gesture_id: GestureId,
        segments: Vec<SegmentReceipt>,
        release_at: Option<u64>,
    ) -> Self {
        let each_once = |ended: fn(&SegmentReceipt) -> &[GestureId]| {
            let mut met = BTreeSet::new();
            let ended = segments.iter().flat_map(ended);
            ended.filter(|gesture| met.insert((*gesture).clone())).cloned().collect()
        };
        let retired = each_once(|segment| &segment.retired);
        let superseded = each_once(|segment| &segment.superseded);

        Self {
            gesture_id,
            segments,
            retired,
            superseded,
            release_at,
        }
    }

    pub fn gesture_id(&self) -> &GestureId {
        &self.gesture_id
    }

    pub fn segments(&self) -> &[SegmentReceipt] {
        &self.segments
    }

    pub fn retired(&self) -> &[GestureId] {
        &self.retired
    }

    pub fn superseded(&self) -> &[GestureId] {
        &self.superseded
    }

    pub fn release_at(&self) -> Option<u64> {
        self.release_at
    }

    // The corpus's form of an act's receipt.
    pub fn canonical(&self) -> Canonical {
        let gestures = |gestures: &[GestureId]| {
            let ids = gestures.iter().map(|gesture| Json::String(gesture.as_str().into()));
            Json::Array(ids.collect())
        };
        let segments = self.segments.iter().map(SegmentReceipt::to_json);
        let release_at = self.release_at.map(|at| Json::Number(Number::count(at)));

        let receipt = ObjectBuilder::new()
            .str("gestureId", self.gesture_id.as_str())
            .json("segments", Json::Array(segments.collect()))
            .json("retired", gestures(&self.retired))
            .json("superseded", gestures(&self.superseded))
            .json("releaseAt", release_at.unwrap_or(Json::Null));
        Canonical::new(&receipt.object())
    }
}

// What one segment of an act wrote: its entries, the record each of its changes names, what it ended, and its stamp, none where it wrote nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentReceipt {
    scope: ScopeRef,
    ids: Vec<RecordId>,
    local_ids: Vec<LocalId>,
    retired: Vec<GestureId>,
    superseded: Vec<GestureId>,
    stamp: Option<Stamp>,
}

impl SegmentReceipt {
    pub(crate) fn new(
        scope: ScopeRef,
        ids: Vec<RecordId>,
        local_ids: Vec<LocalId>,
        retired: Vec<GestureId>,
        superseded: Vec<GestureId>,
        stamp: Option<Stamp>,
    ) -> Self {
        Self {
            scope,
            ids,
            local_ids,
            retired,
            superseded,
            stamp,
        }
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn ids(&self) -> &[RecordId] {
        &self.ids
    }

    pub fn local_ids(&self) -> &[LocalId] {
        &self.local_ids
    }

    pub fn stamp(&self) -> Option<&Stamp> {
        self.stamp.as_ref()
    }

    pub fn to_json(&self) -> Json {
        let local_ids = self.local_ids.iter().map(|id| Json::String(id.text().into()));
        let ids = self.ids.iter().map(RecordId::to_json);

        let receipt = ObjectBuilder::new()
            .str("scope", &self.scope.to_string())
            .json(
                "stamp",
                self.stamp.as_ref().map_or(Json::Null, Stamp::to_json),
            )
            .json("localIds", Json::Array(local_ids.collect()))
            .json("ids", Json::Array(ids.collect()));
        receipt.object()
    }
}

// The local refusal of one segment of an act, counted from its first: what a read through that segment answers too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActRefusal {
    segment: usize,
    refusal: LocalRefusal,
}

impl ActRefusal {
    pub(crate) fn new(segment: usize, refusal: LocalRefusal) -> Self {
        Self { segment, refusal }
    }

    pub fn segment(&self) -> usize {
        self.segment
    }

    pub fn refusal(&self) -> &LocalRefusal {
        &self.refusal
    }

    // The corpus's form of an act's refusal.
    pub fn canonical(&self) -> Canonical {
        let refused = ObjectBuilder::new()
            .str("refused", self.refusal.code())
            .count("segment", self.segment as u64);
        let refused = match self.refusal.detail() {
            Some(detail) => refused.json("detail", detail),
            None => refused,
        };
        Canonical::new(&refused.object())
    }
}

// Why a commit wrote nothing though its request was sound, of the law's closed list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalRefusal {
    // The scope is a tree, or an overlay of one, that the store knows gone or not found, or whose governing record is dead in what is stored.
    ScopeDead,
    // The gesture would leave more records of a type in what is stored than its cap, and more than were there. Nothing is written, and no notice.
    Cap { type_name: Box<str>, cap: u64 },
    // An intent of the gesture would not fit a push alone. A notice holds what the gesture wrote, and nothing else is written.
    TooLarge,
}

impl LocalRefusal {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ScopeDead => "scope-dead",
            Self::Cap { .. } => "cap",
            Self::TooLarge => "too-large",
        }
    }

    // What a product words the refusal from, where there is more to say than its code: the capped type and its cap, both the registry's words, so nothing of a person's.
    pub fn detail(&self) -> Option<Json> {
        match self {
            Self::Cap { type_name, cap } => {
                let detail = ObjectBuilder::new().str("type", type_name).count("cap", *cap);
                Some(detail.object())
            }
            Self::ScopeDead | Self::TooLarge => None,
        }
    }
}

// What the engine does now, which a decision answers and a preparation too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    send: Vec<Outbound>,
    keep_guard: Option<ForkGuard>,
    keyed_through: Option<Key>,
    again: bool,
    ask: Option<ServerAsk>,
    pull: Option<u64>,
    live: bool,
}

impl Next {
    // Nothing to do.
    pub(crate) fn new() -> Self {
        Self {
            send: Vec::new(),
            keep_guard: None,
            keyed_through: None,
            again: false,
            ask: None,
            pull: None,
            live: false,
        }
    }

    pub(crate) fn with_again(self) -> Self {
        Self {
            again: true,
            ..self
        }
    }

    pub(crate) fn with_ask(self, ask: Option<ServerAsk>) -> Self {
        Self { ask, ..self }
    }

    // What holds for whatever answered an instance, in place of what was said before: when the next pull is due, and whether a live socket is kept.
    pub(crate) fn with_standing(self, instance: &Instance) -> Self {
        Self {
            pull: instance.pull_due(),
            live: instance.wants_live(),
            ..self
        }
    }

    // What the live socket is told, in order.
    pub(crate) fn with_said(self, said: Vec<LiveFrame>) -> Self {
        said.into_iter().fold(self, |next, frame| next.with_send(Outbound::Live(frame)))
    }

    pub(crate) fn with_send(mut self, outbound: Outbound) -> Self {
        self.send.push(outbound);
        self
    }

    pub(crate) fn with_keep_guard(self, keep_guard: Option<ForkGuard>) -> Self {
        Self { keep_guard, ..self }
    }

    pub(crate) fn with_keyed_through(self, keyed_through: Key) -> Self {
        Self {
            keyed_through: Some(keyed_through),
            ..self
        }
    }

    // What the host sends, in order.
    pub fn send(&self) -> &[Outbound] {
        &self.send
    }

    // The fork guard the store holds once the writes are in, where they gave it a new one: its host keeps a copy of this one outside every backup, and of no guard it minted that is not named here.
    pub fn keep_guard(&self) -> Option<&ForkGuard> {
        self.keep_guard.as_ref()
    }

    // The key an engine start keyed its store through, where another registry had keyed it and there is more to key: its host asks the same start again with it at once, and until one answers an instance the engine has not started.
    pub fn keyed_through(&self) -> Option<&Key> {
        self.keyed_through.as_ref()
    }

    // Whether the call took a part of what it was given: its host makes the same call again at once, with the instance this one answered.
    pub fn again(&self) -> bool {
        self.again
    }

    // What the host asks the server next and when, in place of what the decision before named; none where the server is not asked before a kick.
    pub fn ask(&self) -> Option<ServerAsk> {
        self.ask
    }

    // The instant of the monotonic clock from which its host asks for the next pull; none while one is out and while there is none to make.
    pub fn pull(&self) -> Option<u64> {
        self.pull
    }

    // Whether the host keeps a live socket: it opens one where none is, and closes the one there is where this says no.
    pub fn live(&self) -> bool {
        self.live
    }
}

// What a host sends for the engine, of a closed list: what its tab tells the other tabs of its store, and what is said over the live socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outbound {
    // The scopes this tab holds open, in the order it opened them.
    Scopes(Vec<OpenScope>),
    Live(LiveFrame),
}

impl Outbound {
    // The post as the store's channel carries it, to which its host adds the id it posts under, or the socket's frame as it is.
    pub fn canonical(&self) -> Canonical {
        match self {
            Self::Scopes(scopes) => {
                let scopes =
                    scopes.iter().map(|scope| Json::String(scope.scope().to_string().into()));
                let post = ObjectBuilder::new()
                    .json("scopes", Json::Array(scopes.collect()))
                    .str("type", "scopes");
                Canonical::new(&post.object())
            }
            Self::Live(frame) => frame.canonical(),
        }
    }
}

// What a preparation answers: the instance to adopt, and what the engine does now. It read no store and wrote none.
#[derive(Debug, PartialEq)]
pub struct Prepared {
    instance: Instance,
    next: Next,
}

impl Prepared {
    pub(crate) fn new(instance: Instance, next: Next) -> Self {
        Self { instance, next }
    }

    pub(crate) fn with_standing(self) -> Self {
        let next = self.next.with_standing(&self.instance);
        Self { next, ..self }
    }

    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    pub fn next(&self) -> &Next {
        &self.next
    }
}

// What an evaluation could not go on without: every selection of the level it reached, so that one load brings them all, or, asked for once every row is in, what only its host makes, an id or random bytes, and what only a product answers.
#[derive(Debug, PartialEq)]
pub struct Lacks {
    rows: Vec<Selection>,
    question: Option<Question>,
    ids: Vec<IdKind>,
    draws: usize,
    // Whether the ids and the bytes are of the act a query reads through, and not of the query.
    act: bool,
}

impl Lacks {
    pub(crate) fn new(rows: Vec<Selection>) -> Self {
        Self {
            rows,
            question: None,
            ids: Vec::new(),
            draws: 0,
            act: false,
        }
    }

    pub(crate) fn with_question(self, question: Question) -> Self {
        Self {
            question: Some(question),
            ..self
        }
    }

    pub(crate) fn with_ids(self, ids: Vec<IdKind>) -> Self {
        Self { ids, ..self }
    }

    pub(crate) fn with_draws(self, draws: usize) -> Self {
        Self { draws, ..self }
    }

    pub(crate) fn of_the_act(self) -> Self {
        Self { act: true, ..self }
    }

    pub fn rows(&self) -> &[Selection] {
        &self.rows
    }

    // The question its host puts to the products it is of, and hands the same call again with their answer.
    pub fn question(&self) -> Option<&Question> {
        self.question.as_ref()
    }

    // The ids its host mints and hands the same call again with, beside those it gave: one for each kind named, a kind as often as the call lacks an id of it.
    pub fn ids(&self) -> &[IdKind] {
        &self.ids
    }

    // Whether its ids and its bytes go to the act a query reads through.
    pub fn is_of_the_act(&self) -> bool {
        self.act
    }

    // How many random bytes its host hands the same call again with, or more; none where it lacks none.
    pub fn draws(&self) -> usize {
        self.draws
    }
}

// What one evaluation of a query answers. A read has no writes and no slice to give back: it borrowed the one it read.
#[derive(Debug)]
pub enum Reading<A> {
    Answered(A),
    Lacks(Lacks),
    // The gate of a write turned away, as a decision is: nothing was to be written, and its caller hears the code.
    Refused(Refusal),
    // The act a reader reads through has a segment that a rule of the device turns away: there is nothing past it to read.
    ActRefused(ActRefusal),
    // Scopes that hold a body no reading reads, which are to be forgotten as after a decision.
    Forgets(UnreadScopes),
    // A stored body no reading goes on past: its table and why, and nothing of the body.
    Corrupt(BodyError),
}

impl<A> Reading<A> {
    // A reading ends as a decision does: nothing is answered, and nothing refused, over a body it did not load.
    pub(crate) fn new(
        ended: Result<A, Stopped>,
        rows: Vec<Selection>,
        registry: &Registry,
        loaded: &Slice,
    ) -> Self {
        match ended {
            Err(Stopped::Corrupt(error)) => match UnreadScopes::behind(&error, registry, loaded) {
                Some(unread) => Self::Forgets(unread),
                None => Self::Corrupt(error),
            },
            Ok(_)
            | Err(
                Stopped::Refused(_)
                | Stopped::Lacking
                | Stopped::LackingIds(_)
                | Stopped::LackingDraws(_)
                | Stopped::Asking(_),
            ) if !rows.is_empty() => Self::Lacks(Lacks::new(rows)),
            Ok(answer) => Self::Answered(answer),
            Err(Stopped::Refused(refusal)) => Self::Refused(refusal),
            Err(Stopped::LackingIds(kinds)) => Self::Lacks(Lacks::new(rows).with_ids(kinds)),
            Err(Stopped::LackingDraws(draws)) => Self::Lacks(Lacks::new(rows).with_draws(draws)),
            Err(Stopped::Asking(_)) => unreachable!("a query asks no product: it reads its rows"),
            // Stopped as lacking with no lack kept: a `Lacks` that names nothing, which a host reports as this library's bug.
            Err(Stopped::Lacking) => Self::Lacks(Lacks::new(rows)),
        }
    }
}

// What a call answers its caller.
#[derive(Debug)]
pub enum Answer {
    Device(Box<Device>),
    View(View),
    Subscriptions(SubscriptionSet),
    // None in a store of no active replica.
    Binding(Option<Binding>),
    Head(Box<Head>),
    // The records named, each in its three forms.
    Records(Box<NamedRecords>),
    // The spent ids among the names asked, in the order of the names.
    Spent(Vec<SpentId>),
    // An id its scope neither draws a record under nor spent.
    RecordId(RecordId),
    // The device rows asked for that the store holds, in the order of their keys.
    DeviceRows(Vec<DeviceRow>),
    Room(Room),
    // The last member of a list in what is stored; none of an empty list.
    LastPlace(Option<ListMember>),
    AnchorPlace(Option<OrderKey>),
    Pulled(PulledScope),
    Notices(Notices),
    UnsentWrites(UnsentWrites),
    QueuedCommands(QueuedCommands),
    // The names of the records an entry of the queue still draws.
    PendingRecords(BTreeSet<RecordName>),
    UndoOffers(UndoOffers),
    AnonCount(RecordCount),
    CleanupOwed(Option<CleanupOwed>),
    Standing(Box<StoreStanding>),
    Due(Due),
    Freshness(Freshness),
}

impl Answer {
    // The answer as it leaves the library: the corpus's canonical device, what the corpus's step of the query answers, or the form of a value no step answers. A host in Rust reads the value itself.
    pub fn canonical(&self) -> Canonical {
        match self {
            Self::Device(device) => device.canonical(),
            Self::View(view) => view.canonical(),
            Self::Subscriptions(set) => set.canonical(),
            Self::Binding(Some(binding)) => Canonical::new(&binding.to_json()),
            Self::Binding(None) => Canonical::new(&Json::Null),
            Self::Head(head) => head.canonical(),
            Self::Records(records) => records.canonical(),
            // Each in the law's form of a spent id.
            Self::Spent(spent) => {
                let mut answer = ObjectWriter::new();
                let mut ids = answer.array("spent");
                spent.iter().for_each(|spent| ids.canonical(&spent.canonical()));
                drop(ids);

                answer.finish()
            }
            Self::RecordId(id) => id.canonical().clone(),
            // Each row's value under its key, as the law's device holds a product's rows.
            Self::DeviceRows(rows) => {
                let rows = rows.iter().fold(ObjectBuilder::new(), |rows, row| {
                    rows.json(row.row_key(), row.value().clone())
                });
                Canonical::new(&rows.object())
            }
            Self::Room(room) => room.canonical(),
            // The member's id and its key, or null of an empty list.
            Self::LastPlace(Some(last)) => {
                let last = ObjectBuilder::new()
                    .json("id", last.id().to_json())
                    .str("key", last.key().as_str());
                Canonical::new(&last.object())
            }
            Self::LastPlace(None) => Canonical::new(&Json::Null),
            // The key alone, or null where the anchor stands in no list.
            Self::AnchorPlace(Some(key)) => Canonical::new(&Json::String(key.as_str().into())),
            Self::AnchorPlace(None) => Canonical::new(&Json::Null),
            Self::Pulled(pulled) => pulled.canonical(),
            Self::Notices(notices) => notices.canonical(),
            Self::UnsentWrites(writes) => writes.canonical(),
            Self::QueuedCommands(commands) => commands.canonical(),
            // Each as a call says a name.
            Self::PendingRecords(names) => {
                let names = names.iter().map(RecordName::to_json);
                Canonical::new(&Json::Array(names.collect()))
            }
            Self::UndoOffers(offers) => offers.canonical(),
            Self::AnonCount(count) => Canonical::new(&count.to_json()),
            Self::CleanupOwed(Some(owed)) => Canonical::new(&owed.to_json()),
            Self::CleanupOwed(None) => Canonical::new(&Json::Null),
            Self::Standing(standing) => Canonical::new(&standing.to_json()),
            Self::Due(due) => Canonical::new(&due.to_json()),
            Self::Freshness(freshness) => Canonical::new(&freshness.to_json()),
        }
    }
}
