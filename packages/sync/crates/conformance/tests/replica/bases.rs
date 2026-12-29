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
use sync_core::id::{RecordId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::call::Query;
use sync_replica::given::Given;
use sync_replica::hooks::questions::ProductHooks;
use sync_replica::model::references::RecordName;
use sync_replica::outcome::DecidedAnswer;
use sync_replica::queries::basis::{Basis, BasisPart};
use sync_replica::queries::typed_query::TypedQuery;
use sync_replica::replica::Replica;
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

impl AskingHost<'_> {
    // Every query over what a store holds that a product may show: of each scope whole, of each of its types, of each record drawn there, and of the rows and the notices.
    fn questions(&self, host: &MemoryHost<'_>) -> Vec<StepCall> {
        let registry = self.replica.registry();
        let device = host.query(&StepCall::device()).unwrap();
        let device = Json::parse(device.as_str().as_bytes()).unwrap();
        let kinds = [ViewKind::Drawn, ViewKind::Stored];

        let probe = ScopeRef::new("self/probe").unwrap();
        let mut questions = vec![
            StepCall::notices("probe"),
            StepCall::device_rows(&probe, &["rack"]),
            StepCall::device_rows_of_kind(&probe, "rack"),
            StepCall::device_rows_of_kind(&probe, "picture"),
        ];

        for scope in Shown::scopes(&device) {
            questions.push(StepCall::queued_commands(&scope));
            questions.push(StepCall::pending_records(&scope));
            questions.push(StepCall::undo_offers(&scope));
            questions.extend(kinds.map(|kind| StepCall::view(&scope, kind)));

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
                questions.extend(kinds.map(|kind| StepCall::named_records(&scope, kind, name)));
                questions.push(StepCall::records(&scope, name));
                questions.push(StepCall::spent(&scope, name));
                questions.push(StepCall::unsent_writes(&scope, name));
            }

            let kind_of_scope = registry.scope_kind(&scope);
            let types = registry.types().iter();
            for type_decl in types.filter(|declared| Some(declared.scope()) == kind_of_scope) {
                let type_name = type_decl.name();
                questions
                    .extend(kinds.map(|kind| StepCall::typed_records(&scope, kind, type_name)));
                if type_decl.cap().is_some() {
                    questions.push(StepCall::room(&scope, type_name));
                }

                for field in type_decl.fields() {
                    if field.orders_records() {
                        questions.push(StepCall::last_place(&scope, type_name, field.name()));
                    }
                    if !field.names_records() {
                        continue;
                    }
                    for name in &names {
                        let id = name.as_array().and_then(|name| name.get(1)).unwrap();
                        questions.extend(kinds.map(|kind| {
                            StepCall::referring(&scope, kind, type_name, field.name(), id)
                        }));
                    }
                }
            }
        }

        questions
    }
}

impl StepHost for AskingHost<'_> {
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError> {
        let before = MemoryHost::reopened(self.replica, self.host.store().clone());
        let decided = self.host.decide_step(call, None)?;

        // A seed is the proof's own, and its host reads the store anew.
        if call.name() != "seedDevice" {
            let asked = self.questions(&before).into_iter().chain(self.questions(&self.host));
            let mut seen = BTreeSet::new();
            for question in asked {
                let args = Canonical::new(question.args()).into_string();
                if !seen.insert((question.name(), args.clone())) {
                    continue;
                }

                let given = Given::new(None, None, None, None);
                let registry = self.replica.registry();
                let query =
                    Query::decode(registry, question.name(), question.args(), given).unwrap();
                let touched = query.basis().is_touched_by(&decided);
                // An answer that waited for a scope to be forgotten counts as one that moved.
                let answered = |host: &MemoryHost<'_>| match host.query(&question) {
                    Ok(answer) => Some(answer),
                    Err(HostError::Forgets(_)) => None,
                    Err(error) => panic!("{error}"),
                };
                let moved = answered(&before) != answered(&self.host);
                assert!(
                    touched || !moved,
                    "{} moved an answer it does not touch: {} {args}",
                    call.name(),
                    question.name(),
                );

                if moved {
                    *self.found.moved.borrow_mut().entry(question.name()).or_default() += 1;
                }
                if !touched {
                    self.found.untouched.set(self.found.untouched.get() + 1);
                }
            }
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

    // `spent` moves with a pull, which no step the runner runs yet is.
    let moved = found.moved.borrow();
    assert_eq!(
        moved.keys().copied().collect::<Vec<_>>(),
        [
            "deviceRows",
            "lastPlace",
            "notices",
            "pendingRecords",
            "queuedCommands",
            "records",
            "referring",
            "room",
            "undoOffers",
            "unsentWrites",
            "view",
        ]
    );
    // Not every answer is asked again at every step, or the proof would hold of any basis at all.
    assert!(found.untouched.get() > 1_000);
}

// No step the runner runs yet moves a record without an entry, as a page pulled does, or signs anybody in. So what each query says is written down too.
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

    let unsent_writes = said(StepCall::unsent_writes(&own, named));
    let queued_commands = said(StepCall::queued_commands(&own));
    let pending_records = said(StepCall::pending_records(&own));
    let undo_offers = said(StepCall::undo_offers(&own));
    assert_eq!(unsent_writes, made_from(vec![BasisPart::Store]));
    assert_eq!(queued_commands, made_from(vec![BasisPart::Store]));
    assert_eq!(pending_records, made_from(vec![queue.clone()]));
    assert_eq!(undo_offers, made_from(vec![queue]));
}
