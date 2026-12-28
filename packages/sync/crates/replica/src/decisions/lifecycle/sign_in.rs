use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::products::ProductDecl;
use sync_core::declarations::registry::Registry;
use sync_core::id::{ProductName, ReplicaId};
use sync_core::json::Json;
use sync_core::stamp::Stamp;

use crate::errors::{BodyError, FrameFault, Refusal, Stopped};
use crate::given::Given;
use crate::hooks::questions::{AskedHooks, HookAnswer, HookAnswers, Hooks};
use crate::identity::{IdKind, Minted};
use crate::journal::value::Journal;
use crate::lineage::adoption::{AddedWork, Adoption};
use crate::lineage::counted::Counted;
use crate::lineage::pending_work::PendingWork;
use crate::lineage::signed_out_work::SignedOutWork;
use crate::model::device_meta::DeviceMeta;
use crate::model::device_row::DeviceRow;
use crate::model::outbox_entry::{EndedEntry, EntryState, IntentEvent, LocalId, OutboxEntry};
use crate::model::replica_meta::{ReplicaMeta, ReplicaState, Replicas};
use crate::model::session::SignInAs;
use crate::outcome::{Decided, DecidedAnswer, Event, SignedIn, StoreChange, Telemetry};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::{Key, Table};
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;

// What a person chose of the work a product was given signed out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInChoice {
    Add,
    Discard,
}

impl SignInChoice {
    pub const ALL: [Self; 2] = [Self::Add, Self::Discard];

    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Discard => "discard",
        }
    }
}

// The answer to one product's question: what was chosen, and the work it was chosen for, where the answer pins it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInAnswer {
    choice: SignInChoice,
    counted: Option<Counted>,
}

impl SignInAnswer {
    pub fn new(choice: SignInChoice, counted: Option<Counted>) -> Self {
        Self { choice, counted }
    }

    // Whether it answers a question as it stands now: one asked of other work is due again.
    pub fn answers(&self, work: &SignedOutWork) -> bool {
        work.counted().is_pinned_by(self.counted.as_ref())
    }
}

// A person signs in to a store nobody is signed in to, by the account whose credential their host holds or by their browser's session, after a hello that said in which products the account holds records. Work made signed out joins the account, and in such a product only by the person's word: until every such question is answered nothing changes hands.
#[derive(Clone, Debug)]
pub struct SignIn {
    signing_in: SignInAs,
    holds_records: BTreeSet<ProductName>,
    answers: BTreeMap<ProductName, SignInAnswer>,
    // Whether work the answers do not cover is asked about: where it is not, all the work joins the account.
    asks: bool,
    replica_id: Option<ReplicaId>,
    hook_answers: HookAnswers,
}

impl SignIn {
    pub const NAME: &'static str = "signIn";

    pub fn new(
        signing_in: SignInAs,
        holds_records: BTreeSet<ProductName>,
        answers: BTreeMap<ProductName, SignInAnswer>,
        replica_id: Option<ReplicaId>,
    ) -> Self {
        Self {
            signing_in,
            holds_records,
            answers,
            asks: true,
            replica_id,
            hook_answers: HookAnswers::default(),
        }
    }

    // The same sign-in once the person has answered all they will: work that came since joins the account whole.
    pub fn asking_nothing_more(self) -> Self {
        Self {
            asks: false,
            ..self
        }
    }

    // The same sign-in with what the products answered of their device rows, so far or since.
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

    // The same sign-in with the id its host minted for it since: the account's own replica takes it, where the account binds no other.
    pub(crate) fn with_minted(self, minted: Minted) -> Self {
        match minted {
            Minted::Replica(replica) => Self {
                replica_id: Some(replica),
                ..self
            },
            Minted::Actor(_) | Minted::ForkGuard(_) | Minted::Gesture(_) => self,
        }
    }

    // The arguments of the corpus's step. A product the registry does not declare may be one the server knows of and this build does not: that the account holds records of it asks nothing here.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let names = [
            "account",
            "asks",
            "counted",
            "decisions",
            "holdsRecords",
            "session",
        ];
        let members = args.as_object().filter(|args| args.holds_only(&names));
        let no_members = "an account or a session, the products it holds records in, answers, their pins, and nothing else";
        let members = members.ok_or(FrameFault::shape("args", no_members))?;

        let signing_in = SignInAs::decode(members.get("account"), members.get("session"));
        let signing_in = signing_in.ok_or(FrameFault::shape(
            "args.account",
            "an account id, or a session's in its place",
        ))?;

        // Only a browser's sign-in ends its asking: any other is resumed by the next start until the person has answered.
        let asks = match (&signing_in, members.get("asks").map(Json::as_bool)) {
            (SignInAs::Account(_) | SignInAs::Session(_), None) => true,
            (SignInAs::Session(_), Some(Some(asks))) => asks,
            (SignInAs::Session(_), Some(None)) | (SignInAs::Account(_), Some(_)) => {
                let of_a_session = "true or false, of a sign-in by its session";
                return Err(FrameFault::shape("args.asks", of_a_session));
            }
        };

        // An object by product; an absent one names none.
        let by_product = |member: &'static str, place: &'static str| match members.get(member) {
            Some(Json::Object(products)) => {
                let products = products.members().iter();
                let products = products
                    .map(|(product, value)| Some((ProductName::new(product).ok()?, value)))
                    .collect::<Option<BTreeMap<ProductName, &Json>>>();
                products.ok_or(FrameFault::shape(place, "an object by product"))
            }
            Some(_) => Err(FrameFault::shape(place, "an object by product")),
            None => Ok(BTreeMap::new()),
        };

        let mut holds_records = BTreeSet::new();
        for (product, holds) in by_product("holdsRecords", "args.holdsRecords")? {
            let holds = holds.as_bool();
            let whether = "whether the account holds records, by product";
            if holds.ok_or(FrameFault::shape("args.holdsRecords", whether))? {
                holds_records.insert(product);
            }
        }

        let mut pins = by_product("counted", "args.counted")?;
        let mut answers = BTreeMap::new();
        for (product, choice) in by_product("decisions", "args.decisions")? {
            let choice = choice.as_str();
            let choice = SignInChoice::ALL.into_iter().find(|known| choice == Some(known.name()));
            let choice = choice.ok_or(FrameFault::shape(
                "args.decisions",
                "add or discard, by product",
            ))?;
            let counted = match pins.remove(&product) {
                Some(pinned) => {
                    let pinned = Counted::decode(pinned);
                    let no_pins =
                        FrameFault::shape("args.counted", "lists of what a question counted");
                    Some(pinned.ok_or(no_pins)?)
                }
                None => None,
            };

            answers.insert(product, SignInAnswer::new(choice, counted));
        }
        if !pins.is_empty() {
            let unanswered = "pins of the products answered alone";
            return Err(FrameFault::shape("args.counted", unanswered));
        }

        let replica_id = match given.take_replica_ids().as_slice() {
            [] => None,
            [replica] => Some(*replica),
            [_, _, ..] => {
                let one = "one replica id at most: a sign-in makes one replica";
                return Err(FrameFault::shape("args.ids", one));
            }
        };

        let sign_in = Self::new(signing_in, holds_records, answers, replica_id);
        let sign_in = match asks {
            true => sign_in,
            false => sign_in.asking_nothing_more(),
        };
        Ok(sign_in.with_hook_answers(given.take_hook_answers()))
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

        // Whose sign-in it is: a session is its account's while the store holds it, and binds nothing after.
        let account = match &self.signing_in {
            SignInAs::Account(account) => account.clone(),
            SignInAs::Session(session) => match device.held_session(session) {
                Some(held) => held.account().clone(),
                None => {
                    return Ok(Decided::new().with_answer(DecidedAnswer::SignInSuperseded));
                }
            },
        };

        // No sign-in passes an open sign-out, and none binds a store an account is signed in to: that account leaves first, or two would hold the store. A page reads its session again and again, so one the store is bound for already is complete.
        if device.sign_out().is_some() {
            return Err(Stopped::Refused(Refusal::SignOutOpen));
        }
        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        let anon = match active.state() {
            ReplicaState::Anon => active,
            ReplicaState::Bound(bound) => {
                return match &self.signing_in {
                    SignInAs::Session(_) if *bound == account => {
                        let complete = DecidedAnswer::SignedIn(SignedIn::complete(Vec::new()));
                        Ok(Decided::new().with_answer(complete))
                    }
                    SignInAs::Session(_) | SignInAs::Account(_) => {
                        Err(Stopped::Refused(Refusal::SignedIn))
                    }
                };
            }
            ReplicaState::Dormant(_) => unreachable!("a dormant replica is never the active one"),
        };
        let dormant = replicas.dormant_of(&account);

        // The queue of nobody's replica, and that of the account's own where it left one here.
        let queued = [KeySet::replica(Table::OutboxEntry, anon.handle())];
        let queued = Queue::read(reader, registry, &queued, &Ending::none())?;
        let left: Vec<KeySet> = dormant
            .iter()
            .map(|dormant| KeySet::replica(Table::OutboxEntry, dormant.handle()))
            .collect();
        let left = Queue::read(reader, registry, &left, &Ending::none())?;
        let (Some(queued), Some(left)) = (queued, left) else {
            return Err(Stopped::Lacking);
        };

        // Every hold ends before the questions, answered or not: Undo does not survive a sign-in.
        let held = queued.entries().iter().filter(|entry| entry.state() == EntryState::Held);
        let released = held.map(|entry| entry.local_id().clone());
        let released = released.fold(StoreChange::new(), |change, local_id| {
            change.with_entry(&local_id)
        });
        let work: Vec<OutboxEntry> =
            queued.entries().iter().map(|entry| entry.clone().released()).collect();
        let hooks = AskedHooks::new(hooks, &self.hook_answers);
        let pending = PendingWork::read(reader, registry, hooks, anon.handle())?;

        // One question for each product the account holds records of and work was made in, in the order of their names, each judged by its own answer.
        let products = registry.products().iter().map(ProductDecl::name);
        let asked = products.filter(|product| self.holds_records.contains(product));
        let due: Vec<SignedOutWork> = asked
            .filter_map(|product| SignedOutWork::new(registry, product, &work, &pending))
            .collect();
        let answers: Vec<Option<&SignInAnswer>> = due
            .iter()
            .map(|asked| self.answers.get(asked.product()).filter(|answer| answer.answers(asked)))
            .collect();
        let answers = answers.into_iter().collect::<Option<Vec<&SignInAnswer>>>();
        let (due, answers) = match (answers, self.asks) {
            (Some(answers), true | false) => (due, answers),
            // Not every question is answered and none is asked again, so the work joins the account whole.
            (None, false) => (Vec::new(), Vec::new()),
            // The sign-in waits, and changes nothing but the holds. The store remembers whose it is for the next start, but for a session's, which the next read of the account asks for again.
            (None, true) => {
                for entry in &work {
                    batch.put(entry);
                }
                let waiting = match &self.signing_in {
                    SignInAs::Account(_) => Some(account),
                    SignInAs::Session(_) => None,
                };
                batch.put(&device.with_pending_sign_in(waiting));

                let answer = DecidedAnswer::SignedIn(SignedIn::waiting(due));
                return Ok(Decided::new().with_change(released).with_answer(answer));
            }
        };

        // The work of each product discarded ends, in the order of the questions, and the rest is the account's.
        let discarded: Vec<&ProductName> = due
            .iter()
            .zip(answers)
            .filter(|(_, answer)| match answer.choice {
                SignInChoice::Discard => true,
                SignInChoice::Add => false,
            })
            .map(|(asked, _)| asked.product())
            .collect();
        let is_of = |entry: &OutboxEntry, product: &ProductName| {
            registry.owns(product, entry.intent().scope())
        };
        let ending: Vec<&OutboxEntry> = discarded
            .iter()
            .flat_map(|product| work.iter().filter(|entry| is_of(entry, product)))
            .collect();
        let ended: Vec<EndedEntry> =
            ending.iter().filter_map(|entry| entry.ended(IntentEvent::Discard)).collect();
        let added =
            work.iter().filter(|entry| !discarded.iter().any(|product| is_of(entry, product)));
        let added: Vec<OutboxEntry> =
            added.map(|entry| entry.clone().owned_by(account.clone())).collect();

        // Work is left to add in the entries, or in a device row of a product that was not discarded.
        let pending_left = pending.products().any(|product| !discarded.contains(&product));
        let leaves_work = !added.is_empty() || pending_left;

        // The replica the account takes is its own, which lay dormant; or nobody's, bound as it stands, where work is left in it; or a new one beside nobody's, whose id is asked for once every row is in.
        let taken = match (dormant, leaves_work, self.replica_id) {
            (Some(own), true | false, _) => own.clone(),
            (None, true, _) => anon.clone(),
            (None, false, Some(replica)) => ReplicaMeta::first(replica),
            (None, false, None) => return Err(Stopped::LackingIds(vec![IdKind::Replica])),
        };
        let bound_in_place = taken.handle() == anon.handle();
        let joins_own = dormant.is_some() && leaves_work;

        // The journal of nobody's replica without the products that are discarded, read only where one is, or where it joins the account's.
        let journal = match joins_own || !discarded.is_empty() {
            true => Some(Journal::read(reader, registry, anon.handle())?.ok_or(Stopped::Lacking)?),
            false => None,
        };
        let journaled = journal.as_ref().map(Journal::keys).unwrap_or_default();
        let waited = journal.as_ref().map(Journal::waiting).unwrap_or_default();
        let journal = journal.map(|journal| {
            discarded.iter().fold(journal, |journal, product| {
                let ended = ending.iter().filter(|entry| is_of(entry, product));
                let ended: Vec<&LocalId> = ended.map(|entry| entry.local_id()).collect();
                journal.without_product(registry, product, &ended)
            })
        });
        let settled = journal.as_ref().map(|journal| journal.settled_among(&waited));
        let mut telemetry = Telemetry::settled(&settled.unwrap_or_default());

        // The work joins what the account left here, behind it, with what else nobody's replica kept.
        let left = left.entries().iter();
        let left: Vec<OutboxEntry> =
            left.map(|entry| entry.clone().owned_by(account.clone())).collect();
        let (added, journal, adoption) = match (joins_own, journal) {
            (true, Some(journal)) => {
                let added = AddedWork::new(anon.handle(), added, journal, &pending, &discarded);
                let adoption =
                    Adoption::read(reader, registry, hooks, added, taken.handle(), &left)?;
                (Vec::new(), None, Some(adoption))
            }
            (true, None) => unreachable!("a journal that joins another was read"),
            (false, journal) => (added, journal, None),
        };

        // The device rows a discarded product loses in the replica that stays the active one, which its observers are told of by name.
        let discarded_rows: Vec<KeySet> = discarded
            .iter()
            .map(|product| KeySet::product_rows(anon.handle(), product.as_str()))
            .collect();
        let named_rows = discarded_rows.iter().filter(|_| bound_in_place);
        let named_rows: Vec<Selection> = named_rows.cloned().map(Selection::new).collect();
        let named_rows = reader.select_all(&named_rows).ok_or(Stopped::Lacking)?;
        let named_rows = named_rows.into_iter().flatten();
        let named_rows = named_rows.filter_map(|row| DeviceRow::legible(row, registry).transpose());
        let named_rows = named_rows.collect::<Result<Vec<DeviceRow>, BodyError>>()?;

        // Nobody's replica gives up what is discarded, or goes whole once its work is another's. One left beside the account's keeps no tree a person opened signed out: nothing reconciles it while it lies there, and whoever is at the device next would read it.
        if joins_own {
            for table in KeySet::whole_replica(anon.handle()) {
                batch.delete(table);
            }
        } else {
            let ended_keys =
                ending.iter().flat_map(|entry| entry.keys()).collect::<BTreeSet<Key>>();
            batch.delete(KeySet::keys(ended_keys));
            for rows in discarded_rows {
                batch.delete(rows);
            }
            if let Some(journal) = &journal {
                let dropped = journaled.difference(&journal.keys()).cloned().collect();
                batch.delete(KeySet::keys(dropped));
                journal.offload(batch);
            }

            let trees = KeySet::followed_trees(anon.handle()).into_iter();
            for followed in trees.filter(|_| !bound_in_place) {
                batch.delete(followed);
            }
        }

        // What the account's own replica followed when it was left is stale, and it follows every scope anew.
        if dormant.is_some() {
            batch.delete(KeySet::replica(Table::CursorRec, taken.handle()));
            batch.delete(KeySet::replica(Table::ConfirmedRow, taken.handle()));
        }

        // Every entry of the account's replica is the account's, and the replica's clock is past each stamp they carry.
        let adopted = adoption.as_ref().map(Adoption::entries).unwrap_or_default();
        let owned: Vec<&OutboxEntry> = left.iter().chain(&added).chain(adopted).collect();
        let stamps: Vec<Stamp> = owned.iter().flat_map(|entry| entry.stamps()).collect();
        for entry in &owned {
            batch.put(*entry);
        }
        if let Some(adoption) = &adoption {
            adoption.offload(batch);
        }
        batch.put(&taken.clone().signed_in(account.clone()).observing(&stamps));

        // The store's own record: nothing waits, and nobody's replica, where it went, is one it let go. A session that last pushed for a replica the store never held finds a store its browser cleared.
        let kept = replicas.metas().iter().filter(|meta| !joins_own || *meta != anon);
        let held: Vec<&ReplicaId> = kept.chain([&taken]).map(ReplicaMeta::replica).collect();
        let is_cleared = match &self.signing_in {
            SignInAs::Session(_) => device.finds_itself_cleared(&account, &held),
            SignInAs::Account(_) => false,
        };
        let let_go: Vec<ReplicaId> = joins_own.then_some(*anon.replica()).into_iter().collect();
        let device = device.with_pending_sign_in(None);
        let device = match is_cleared {
            true => {
                telemetry.push(Telemetry::StoreCleared);
                device.with_store_cleared(account)
            }
            false => device,
        };
        batch.put(&device.letting_go(&let_go));

        // Nobody's replica bound in place is the active one still, and shows what it showed but for what was discarded. Another that became active is told of as an event, for it shows other records under every name.
        let ended_change = StoreChange::new().with_ended(&ended);
        let (change, events) = match bound_in_place {
            true => {
                let change = owned.iter().fold(ended_change, |change, entry| {
                    change.with_entry(entry.local_id())
                });
                let effects = ending.iter().flat_map(|entry| entry.effects());
                let change = effects.fold(change, |change, (scope, delta)| {
                    change.with_record(scope, delta.name())
                });
                let change = named_rows.iter().fold(change, |change, row| {
                    change.with_row(row.product(), row.row_key())
                });
                (change, Vec::new())
            }
            false => {
                let changed = Event::ActiveReplicaChanged {
                    previous: *anon.replica(),
                    replica: *taken.replica(),
                };
                (ended_change, vec![changed])
            }
        };

        let answer = DecidedAnswer::SignedIn(SignedIn::complete(due));
        let decided = Decided::new().with_change(change).with_answer(answer).with_events(events);
        Ok(decided.with_telemetry(telemetry))
    }
}
