use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::errors::HostError;
use sync_conformance::ledger::LEDGER;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost, StepHosts, VectorTerms};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_conformance::replica::probe_hooks::ProbeHooks;
use sync_conformance::replica::shown::Shown;
use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_replica::call::Query;
use sync_replica::given::Given;
use sync_replica::hooks::questions::ProductHooks;
use sync_replica::model::references::RecordName;
use sync_replica::outcome::{Decided, DecidedAnswer, Moved};
use sync_replica::queries::arguments::{ScopeNames, ScopePart};
use sync_replica::queries::basis::{Basis, BasisPart};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::kept_work::KeptWorkQuery;
use sync_replica::queries::received::ReceivedQuery;
use sync_replica::queries::typed_query::TypedQuery;
use sync_replica::queries::whole::WholeQuery;
use sync_replica::replica::Replica;
use sync_replica::store::key::Key;
use sync_replica::views::view::ViewKind;

// What an answer was made from. Every step of the corpus is held to it: each query a product shows an answer of is asked before the step and after it, and one whose answer moved must have been touched.

// What the steps of the corpus found, over every host that was opened: how often an answer of each query moved, and how many answers a step did not touch.
#[derive(Default)]
struct Found {
    moved: RefCell<BTreeMap<&'static str, usize>>,
    untouched: Cell<usize>,
}

struct AskingHosts {
    replica: Replica,
    products: Arc<dyn ProductHooks>,
    found: Rc<Found>,
}

impl StepHosts for AskingHosts {
    fn open(&self) -> Box<dyn StepHost + '_> {
        Box::new(AskingHost {
            replica: &self.replica,
            host: MemoryHost::new(&self.replica).with_products(Arc::clone(&self.products)),
            found: &self.found,
        })
    }

    fn under(&self, terms: VectorTerms) -> Box<dyn StepHosts> {
        let replica = self.replica.with_limits(terms.limits());
        Box::new(Self {
            replica: replica.with_hooks(terms.products().hooks()).unwrap(),
            products: Arc::clone(terms.products()),
            found: Rc::clone(&self.found),
        })
    }
}

struct AskingHost<'h> {
    replica: &'h Replica,
    host: MemoryHost<'h>,
    found: &'h Found,
}

// A question of what a store holds: a call the corpus names, or one that only a host in Rust asks, by its own type.
enum Question {
    Called(Box<StepCall>),
    Binding,
    KeptWork,
    Whole(ScopeRef),
    Received(ScopeRef, Option<RecordName>),
}

impl Question {
    fn name(&self) -> &'static str {
        match self {
            Self::Called(call) => call.name(),
            Self::Binding => BindingQuery::NAME,
            Self::KeptWork => KeptWorkQuery::NAME,
            Self::Whole(_) => WholeQuery::NAME,
            Self::Received(_, _) => ReceivedQuery::NAME,
        }
    }

    fn asked(&self) -> String {
        match self {
            Self::Called(call) => Canonical::new(call.args()).into_string(),
            Self::Binding | Self::KeptWork => String::new(),
            Self::Whole(scope) => scope.to_string(),
            Self::Received(scope, name) => format!("{scope} {name:?}"),
        }
    }

    fn received(scope: &ScopeRef, name: &Option<RecordName>) -> ReceivedQuery {
        let of = match name {
            Some(name) => {
                let names = BTreeSet::from([name.clone()]);
                ScopePart::Named(ScopeNames::new(scope.clone(), names))
            }
            None => ScopePart::Whole(scope.clone()),
        };
        ReceivedQuery::new(of)
    }

    fn basis(&self, registry: &Registry) -> Basis {
        match self {
            Self::Called(call) => {
                let given = Given::new(None, None, None, None);
                Query::decode(registry, call.name(), call.args(), given).unwrap().basis()
            }
            Self::Binding => BindingQuery.basis(),
            Self::KeptWork => KeptWorkQuery.basis(),
            Self::Whole(scope) => WholeQuery::new(scope.clone()).basis(),
            Self::Received(scope, name) => Question::received(scope, name).basis(),
        }
    }

    // None while a scope is to be forgotten first, which counts as an answer that moves.
    fn answer(&self, host: &MemoryHost<'_>) -> Option<String> {
        let answer = match self {
            Self::Called(call) => host.query(call).map(Canonical::into_string),
            Self::Binding => host.read(&BindingQuery).map(|binding| format!("{binding:?}")),
            Self::KeptWork => host.read(&KeptWorkQuery).map(|is_kept| is_kept.to_string()),
            Self::Whole(scope) => {
                let is_whole = host.read(&WholeQuery::new(scope.clone()));
                is_whole.map(|is_whole| is_whole.to_string())
            }
            Self::Received(scope, name) => {
                let received = host.read(&Question::received(scope, name));
                received.map(|received| format!("{received:?}"))
            }
        };

        match answer {
            Ok(answer) => Some(answer),
            Err(HostError::Forgets(_)) => None,
            Err(error) => panic!("{error}"),
        }
    }
}

impl AskingHost<'_> {
    // Every query over what a store holds that a product may show: whose it is, of each scope whole, of each of its types, of each record drawn there, and of the rows and the notices.
    fn questions(&self, host: &MemoryHost<'_>) -> Vec<Question> {
        let registry = self.replica.registry();
        let device = host.query(&StepCall::device()).unwrap();
        let device = Json::parse(device.as_str().as_bytes()).unwrap();
        let kinds = [ViewKind::Drawn, ViewKind::Stored];

        let probe = ScopeRef::new("self/probe").unwrap();
        let mut calls = vec![
            StepCall::notices("probe"),
            StepCall::device_rows(&probe, &["rack"]),
            StepCall::device_rows_of_kind(&probe, "rack"),
            StepCall::device_rows_of_kind(&probe, "picture"),
        ];

        let scopes = Shown::scopes(&device);
        let known = Shown::active_replica(&device).and_then(|replica| replica.get("known"));
        let known = known.and_then(Json::as_object).map(Object::members).unwrap_or_default();
        let known = known.iter().map(|(scope, _)| ScopeRef::new(scope).unwrap());
        let mut questions: Vec<Question> =
            known.chain(scopes.clone()).map(Question::Whole).collect();
        questions.extend([Question::Binding, Question::KeptWork]);

        for scope in scopes {
            calls.push(StepCall::queued_commands(&scope));
            calls.push(StepCall::pending_records(&scope));
            calls.push(StepCall::undo_offers(&scope));
            calls.extend(kinds.map(|kind| StepCall::view(&scope, kind)));
            questions.push(Question::Received(scope.clone(), None));

            // A scope that is to be forgotten shows nothing yet.
            let view = match host.query(&StepCall::view(&scope, ViewKind::Drawn)) {
                Ok(view) => view,
                Err(HostError::Forgets(_)) => continue,
                Err(error) => panic!("{error}"),
            };
            let view = Json::parse(view.as_str().as_bytes()).unwrap();
            let records = view.get("records").and_then(Json::as_array).unwrap();
            let names: Vec<Json> = records
                .iter()
                .map(|record| {
                    let name = ["t", "id"].map(|member| record.get(member).unwrap().clone());
                    Json::Array(Box::new(name))
                })
                .collect();
            for name in &names {
                let name = std::slice::from_ref(name);
                calls.extend(kinds.map(|kind| StepCall::named_records(&scope, kind, name)));
                calls.push(StepCall::records(&scope, name));
                calls.push(StepCall::spent(&scope, name));
                calls.push(StepCall::unsent_writes(&scope, name));

                let name = RecordName::decode_each_once(&Json::Array(name.into())).unwrap();
                questions.push(Question::Received(scope.clone(), name.into_iter().next()));
            }

            let kind_of_scope = registry.scope_kind(&scope);
            let types = registry.types().iter();
            for type_decl in types.filter(|declared| Some(declared.scope()) == kind_of_scope) {
                let type_name = type_decl.name();
                calls.extend(kinds.map(|kind| StepCall::typed_records(&scope, kind, type_name)));
                if type_decl.cap().is_some() {
                    calls.push(StepCall::room(&scope, type_name));
                }

                for field in type_decl.fields() {
                    if field.orders_records() {
                        calls.push(StepCall::last_place(&scope, type_name, field.name()));
                    }
                    if !field.names_records() {
                        continue;
                    }
                    for name in &names {
                        let id = name.as_array().and_then(|name| name.get(1)).unwrap();
                        calls.extend(kinds.map(|kind| {
                            StepCall::referring(&scope, kind, type_name, field.name(), id)
                        }));
                    }
                }
            }
        }

        questions.extend(calls.into_iter().map(Box::new).map(Question::Called));
        questions
    }

    // One turn, and every question before it and after it.
    fn turn(&mut self, call: &StepCall, keyed_through: Option<Key>) -> Result<Decided, HostError> {
        let before = MemoryHost::reopened(self.replica, self.host.store().clone());
        let decided = self.host.decide_step(call, keyed_through)?;

        // A seed is the proof's own, and its host reads the store anew.
        if call.name() == "seedDevice" {
            return Ok(decided);
        }

        let asked = self.questions(&before).into_iter().chain(self.questions(&self.host));
        let moved_here = Moved::new(&decided);
        let mut seen = BTreeSet::new();
        for question in asked {
            if !seen.insert((question.name(), question.asked())) {
                continue;
            }

            let touched = question.basis(self.replica.registry()).is_touched_by(&moved_here);
            let moved = question.answer(&before) != question.answer(&self.host);
            assert!(
                touched || !moved,
                "{} moved an answer it does not touch: {} {}",
                call.name(),
                question.name(),
                question.asked(),
            );

            if moved {
                *self.found.moved.borrow_mut().entry(question.name()).or_default() += 1;
            }
            if !touched {
                self.found.untouched.set(self.found.untouched.get() + 1);
            }
        }

        Ok(decided)
    }
}

impl StepHost for AskingHost<'_> {
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError> {
        let mut decided = self.turn(call, None)?;
        while let Some(keyed_through) = decided.next().keyed_through().cloned() {
            decided = self.turn(call, Some(keyed_through))?;
        }

        let mut turns = 1;
        while decided.next().again() && call.goes_on_after(turns) {
            decided = self.turn(&call.next_turn(), None)?;
            turns += 1;
        }

        let answer = decided.answer().map(DecidedAnswer::canonical);
        Ok(answer.unwrap_or_else(|| Canonical::new(&Json::Null)))
    }

    fn query(&self, call: &StepCall) -> Result<Canonical, HostError> {
        self.host.query(call)
    }

    fn events(&self) -> &[Canonical] {
        self.host.events()
    }

    fn telemetry(&self) -> &[Canonical] {
        self.host.telemetry()
    }

    fn changes(&self) -> &[Canonical] {
        self.host.changes()
    }
}

#[test]
fn over_every_step_of_the_corpus_an_answer_that_moved_was_made_from_what_the_step_moved() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let found = Rc::new(Found::default());
    let hosts = AskingHosts {
        replica: Replica::new(load_probe_registry().unwrap()),
        products: Arc::new(ProbeHooks),
        found: Rc::clone(&found),
    };

    LEDGER.step(&corpus, &hosts).unwrap();

    // Nothing moves what `spent` answers of a record that is drawn.
    let moved = found.moved.borrow();
    assert_eq!(
        moved.keys().copied().collect::<Vec<_>>(),
        [
            "binding",
            "deviceRows",
            "keptWork",
            "lastPlace",
            "notices",
            "pendingRecords",
            "queuedCommands",
            "received",
            "records",
            "referring",
            "room",
            "undoOffers",
            "unsentWrites",
            "view",
            "whole",
        ]
    );
    // Not every answer is asked again at every step, or the proof would hold of any basis at all.
    assert!(found.untouched.get() > 1_000);
}

// No step moves every answer, and one may say it was made from more than it was. So what each query says is written down too.
#[test]
fn each_query_says_all_it_was_made_from() {
    let registry = load_probe_registry().unwrap();
    let own = ScopeRef::new("self/probe").unwrap();
    let first_run = Json::parse(br#""first_run""#).unwrap();
    let card = Json::parse(br#"["card","card0001"]"#).unwrap();
    let named = std::slice::from_ref(&card);
    let said = |call: StepCall| {
        let given = Given::new(None, None, None, None);
        Query::decode(&registry, call.name(), call.args(), given).unwrap().basis()
    };

    let made_from = |parts: Vec<BasisPart>| parts.into_iter().fold(Basis::default(), Basis::with);
    let cards = BasisPart::Type(own.clone(), "card".into());
    let one_card = RecordName::new("card", RecordId::named("card0001"));
    let one_card = BasisPart::Records(own.clone(), BTreeSet::from([one_card]));
    let queue = BasisPart::Queue;

    let drawn = said(StepCall::typed_records(&own, ViewKind::Drawn, "card"));
    let stored = said(StepCall::typed_records(&own, ViewKind::Stored, "card"));
    assert_eq!(drawn, made_from(vec![cards.clone()]));
    assert_eq!(stored, made_from(vec![cards.clone(), queue.clone()]));

    let laps = BasisPart::Type(own.clone(), "lap".into());
    let drawn = said(StepCall::referring(
        &own,
        ViewKind::Drawn,
        "lap",
        "runId",
        &first_run,
    ));
    let stored = said(StepCall::referring(
        &own,
        ViewKind::Stored,
        "lap",
        "runId",
        &first_run,
    ));
    assert_eq!(drawn, made_from(vec![laps.clone()]));
    assert_eq!(stored, made_from(vec![laps, queue.clone()]));

    let room = said(StepCall::room(&own, "card"));
    let last_place = said(StepCall::last_place(&own, "card", "ord"));
    assert_eq!(room, made_from(vec![cards.clone(), queue.clone()]));
    assert_eq!(last_place, made_from(vec![cards, queue.clone()]));

    let records = said(StepCall::records(&own, named));
    let spent = said(StepCall::spent(&own, named));
    assert_eq!(records, made_from(vec![one_card.clone(), queue.clone()]));
    assert_eq!(spent, made_from(vec![one_card]));

    // What a server gave, whose the replica is and whether a scope is here stand on no entry, so one that is only sent or answered moves none of them.
    let received = Question::Received(own.clone(), None).basis(&registry);
    let binding = Question::Binding.basis(&registry);
    let kept_work = Question::KeptWork.basis(&registry);
    let whole = Question::Whole(own.clone()).basis(&registry);
    let arrival = BasisPart::Arrival(own.clone());
    assert_eq!(received, made_from(vec![BasisPart::Scope(own.clone())]));
    assert_eq!(binding, made_from(vec![BasisPart::Binding]));
    assert_eq!(kept_work, made_from(vec![BasisPart::Store]));
    assert_eq!(whole, made_from(vec![BasisPart::Binding, arrival]));

    let unsent_writes = said(StepCall::unsent_writes(&own, named));
    let queued_commands = said(StepCall::queued_commands(&own));
    let pending_records = said(StepCall::pending_records(&own));
    let undo_offers = said(StepCall::undo_offers(&own));
    assert_eq!(unsent_writes, made_from(vec![BasisPart::Store]));
    assert_eq!(queued_commands, made_from(vec![BasisPart::Store]));
    assert_eq!(pending_records, made_from(vec![queue.clone()]));
    assert_eq!(undo_offers, made_from(vec![queue]));
}
