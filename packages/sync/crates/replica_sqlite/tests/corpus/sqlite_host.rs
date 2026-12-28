use std::cell::RefCell;
use std::collections::BTreeMap;
use std::mem;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use sync_conformance::errors::HostError;
use sync_conformance::replica::client_steps::{StepCall, StepHost, StepHosts, VectorTerms};
use sync_conformance::replica::probe_hooks::ProbeHooks;
use sync_conformance::replica::shown::Shown;
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::id::{GestureId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::call::{Call, Query, Request};
use sync_replica::given::Given;
use sync_replica::hooks::questions::ProductHooks;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::value::Instance;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::outcome::{Decided, DecidedAnswer, Event, StoreChange, Telemetry};
use sync_replica::queries::arguments::ScopePart;
use sync_replica::queries::device::DeviceQuery;
use sync_replica::queries::kept_view::KeptView;
use sync_replica::queries::view::ViewQuery;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::connections::{Reader, Writer};
use sync_replica_sqlite::entropy::Entropy;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::file::StoreFile;
use sync_replica_sqlite::turn::ActSoFar;

// A phone's host in the proof: a store in a file, with the connection that writes it and one that only reads, and the instance each of its tabs holds between two calls.
pub struct SqliteHost<'r> {
    replica: &'r Replica,
    products: Arc<dyn ProductHooks>,
    writer: Writer,
    // A reading holds its connection for itself, and the runner lends a query its host.
    reader: RefCell<Reader>,
    tabs: BTreeMap<EngineActor, Instance>,
    // What its decisions told whoever observes the engine, in order.
    events: Vec<Canonical>,
    // What they reported to whoever runs the service, in order.
    telemetry: Vec<Canonical>,
    // What they moved in what the active replica shows, in order.
    changes: Vec<Canonical>,
    // What is drawn of each scope, kept from decision to decision.
    kept_views: Vec<KeptView>,
    // The most rounds a decision of each kind of request took.
    most_rounds: BTreeMap<&'static str, usize>,
}

impl<'r> SqliteHost<'r> {
    pub fn new(replica: &'r Replica, path: &Path) -> Self {
        let file = StoreFile::new(path);
        let writer = file.open_writer().unwrap();
        let reader = file.open_reader().unwrap();

        Self {
            replica,
            products: Arc::new(ProbeHooks),
            writer,
            reader: RefCell::new(reader),
            tabs: BTreeMap::new(),
            events: Vec::new(),
            telemetry: Vec::new(),
            changes: Vec::new(),
            kept_views: Vec::new(),
            most_rounds: BTreeMap::new(),
        }
    }

    // The same host, whose products have these hooks in place of the probe's own.
    pub fn with_products(self, products: Arc<dyn ProductHooks>) -> Self {
        Self { products, ..self }
    }

    pub fn most_rounds(&self) -> &BTreeMap<&'static str, usize> {
        &self.most_rounds
    }

    // Holds each view kept from before a decision, brought up to date by what the decision names, to a reading of its whole scope after it. A store that does not decode shows nothing to hold one to.
    fn prove_kept_views(&mut self, decided: &Decided) {
        let reader = self.reader.get_mut();
        let registry = self.replica.registry();
        let kept = mem::take(&mut self.kept_views).into_iter();
        let mut kept: Vec<KeptView> =
            kept.filter_map(|kept| kept.after(registry, decided)).collect();

        let Ok(device) = reader.read(self.replica, &DeviceQuery::Stored) else {
            return;
        };
        let device = Json::parse(device.canonical().as_str().as_bytes()).unwrap();
        for scope in Shown::scopes(&device) {
            let of = ScopePart::Whole(scope.clone());
            let whole = ViewQuery::new(ScopePart::Whole(scope), ViewKind::Drawn);
            let Ok(fresh) = reader.read(self.replica, &whole) else {
                continue;
            };

            let place = kept.iter().position(|kept| kept.is_of(&of));
            let Some(before) = place.map(|place| kept.swap_remove(place)) else {
                self.kept_views.push(KeptView::new(&of, Arc::new(fresh)));
                continue;
            };
            let after = match before.unread() {
                Some(unread) => before.with_read(reader.read(self.replica, &unread).unwrap()),
                None => before,
            };
            assert_eq!(**after.view(), fresh, "a kept view of {}", of.scope());
            self.kept_views.push(after);
        }
    }

    // What the call's table names beside its arguments. A tab that never asked holds an instance that only started.
    fn given(&self, call: &StepCall) -> Given {
        let instance = call.tab().map(|actor| {
            let held = self.tabs.get(&actor).cloned();
            held.unwrap_or_else(|| Instance::new(actor))
        });
        let given = Given::new(
            instance,
            call.moment().cloned(),
            call.gesture_ids().map(<[GestureId]>::to_vec),
            call.draws().map(<[u8]>::to_vec),
        );
        given.with_minted(
            call.replica_ids().map(<[ReplicaId]>::to_vec),
            call.actors().map(<[EngineActor]>::to_vec),
            call.fork_guards().map(<[ForkGuard]>::to_vec),
        )
    }

    // What ended a turn, as every host of the proof tells it. A file that did not answer is no answer of the replica's, so no vector may expect it.
    fn told(error: TurnError) -> HostError {
        match error {
            TurnError::File(fault) => panic!("the store did not answer: {fault}"),
            TurnError::Refused(refusal) => HostError::Refused(refusal),
            TurnError::ActRefused(refusal) => HostError::ActRefused(refusal.canonical()),
            TurnError::Forgets(unread) => HostError::Forgets(unread.canonical()),
            TurnError::Corrupt(error) => HostError::Corrupt(error),
            TurnError::NothingNew(error) => HostError::NothingNew(error),
            TurnError::LacksIds { call, kinds } => HostError::LacksIds {
                call,
                kinds: kinds.into_iter().map(|kind| kind.name().into()).collect(),
            },
            TurnError::LacksDraws { call, draws } => HostError::LacksDraws { call, draws },
            TurnError::Question(_) => unreachable!("the corpus runs no product's function"),
        }
    }
}

impl StepHost for SqliteHost<'_> {
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError> {
        let mut keyed_through = None;
        let mut turns = 0;
        let mut call = call.clone();
        let decided = loop {
            let given = self.given(&call).with_keyed_through(keyed_through);
            let given = given.with_body(call.body().map(<[u8]>::to_vec));
            let request = Request::decode(self.replica.registry(), call.name(), call.args(), given);
            let request = Call::new(request.map_err(HostError::Arguments)?);

            let products = Arc::clone(&self.products);
            let turn = self.writer.turn(self.replica).unwrap();
            let turn = turn.with_products(products.as_ref());
            let mut rounds = Rounds::new(call.name());
            let decided = turn.decide(request, &NoBytes, &mut rounds).map_err(Self::told)?;
            if let Some(instance) = decided.instance() {
                self.tabs.insert(*instance.actor(), instance.clone());
            }
            self.events.extend(decided.events().iter().map(Event::canonical));
            self.telemetry.extend(decided.telemetry().iter().map(Telemetry::canonical));
            self.changes.extend(decided.change().map(StoreChange::canonical));
            self.prove_kept_views(&decided);
            let most = self.most_rounds.entry(call.name()).or_default();
            *most = rounds.count().max(*most);

            keyed_through = decided.next().keyed_through().cloned();
            turns += 1;
            let again = decided.next().again() && call.goes_on_after(turns);
            if keyed_through.is_none() && !again {
                break decided;
            }
            if again {
                call = call.next_turn();
            }
        };

        let answer = decided.answer().map(DecidedAnswer::canonical);
        Ok(answer.unwrap_or_else(|| Canonical::new(&Json::Null)))
    }

    fn query(&self, call: &StepCall) -> Result<Canonical, HostError> {
        let query = Query::decode(
            self.replica.registry(),
            call.name(),
            call.args(),
            self.given(call),
        );
        let query = query.map_err(HostError::Arguments)?;

        let mut reader = self.reader.borrow_mut();
        let Some(act) = call.act() else {
            let answer = reader.read(self.replica, &query);
            return Ok(answer.map_err(Self::told)?.canonical());
        };
        let act = Request::decode(
            self.replica.registry(),
            act.name(),
            act.args(),
            self.given(act),
        );
        let Request::CommitAct(act) = act.map_err(HostError::Arguments)? else {
            unreachable!("a query is read through an act")
        };
        let turn = reader.turn(self.replica).unwrap();
        let mut so_far = ActSoFar::new(*act, &NoBytes);
        let answer = turn.read_through(Some(&mut so_far), &query);
        Ok(answer.map_err(Self::told)?.canonical())
    }

    fn events(&self) -> &[Canonical] {
        &self.events
    }

    fn telemetry(&self) -> &[Canonical] {
        &self.telemetry
    }

    fn changes(&self) -> &[Canonical] {
        &self.changes
    }
}

// The ids and the random bytes of a vector are the corpus's own, which come with the call: a decision that lacks some is told so, and is asked again with them.
struct NoBytes;

impl Entropy for NoBytes {
    fn draw(&self, _count: usize) -> Option<Vec<u8>> {
        None
    }
}

// Each vector's host keeps its store in a file of its own, in one folder that goes with the last of them.
pub struct SqliteHosts {
    replica: Replica,
    products: Arc<dyn ProductHooks>,
    folder: Rc<ScratchFolder>,
}

impl SqliteHosts {
    pub fn new(replica: Replica, folder: ScratchFolder) -> Self {
        Self {
            replica,
            products: Arc::new(ProbeHooks),
            folder: Rc::new(folder),
        }
    }
}

impl StepHosts for SqliteHosts {
    fn open(&self) -> Box<dyn StepHost + '_> {
        let host = SqliteHost::new(&self.replica, &self.folder.new_store());
        Box::new(host.with_products(Arc::clone(&self.products)))
    }

    fn under(&self, terms: VectorTerms) -> Box<dyn StepHosts> {
        let replica = self.replica.with_limits(terms.limits());
        Box::new(Self {
            replica: replica.with_hooks(terms.products().hooks()).unwrap(),
            products: Arc::clone(terms.products()),
            folder: Rc::clone(&self.folder),
        })
    }
}
