use std::collections::BTreeMap;
use std::fs;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::Arc;

use sync_conformance::budgets::{BUDGETS, Budgets, OperationBudget};
use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::families::admit::{AdmitVector, ProbeAdmission};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::cut_store::Cuts;
use sync_conformance::families::effect_plan::{PlannedCommands, PlannedInverses, PlannedRules};
use sync_conformance::families::probe_server::ProbeServer;
use sync_conformance::families::sent::{SentRequest, Unanswered};
use sync_conformance::ledger::{LEDGER, Standing};
use sync_conformance::postgres::InPostgres;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::relay::Break;
use sync_conformance::runner::{StoreRunner, VectorFamily};
use sync_conformance::stores::CorpusStore;
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::{AccountId, ScopeKey, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::rules::ProbeRules;
use sync_server::actions::push::PushLimits;
use sync_server::errors::{AdmitError, CallError, FaultCount};
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::publisher::Frame;
use sync_server::ports::store::{Request, RequestState};

use crate::budgets::sent_days;
use crate::database::with_database;

// What an admission was answered, every table it left, and every frame published by then.
#[derive(Debug, PartialEq)]
struct Admission {
    answer: String,
    state: Json,
    frames: Vec<Frame>,
}

impl Admission {
    // Sent `later_ms` after its time, so that no earlier attempt shows in the server's stamps.
    async fn new(
        vector: &AdmitVector<'_>,
        engine: &CorpusEngine<'_, InPostgres, PlannedRules, PlannedCommands, PlannedInverses>,
        later_ms: u64,
    ) -> Self {
        let server_now = EpochMs::new(vector.server_now().get() + later_ms).unwrap();
        engine.wall().set(server_now);

        let answer = match vector.sent().admit(engine.engine()).await {
            Ok(answer) => Canonical::new(&answer.to_json()).as_str().to_string(),
            Err(Unanswered::Replica(AdmitError::Transient(_))) => "transient".to_string(),
            Err(Unanswered::Replica(AdmitError::Faulted {
                count: FaultCount::Counted(faults),
                ..
            })) => format!("fault {faults}"),
            Err(unanswered) => unanswered.to_string(),
        };

        let state = engine.state(ServerClock::new(0, 0).unwrap()).await.unwrap();
        Self {
            answer,
            state: state.to_json().unwrap(),
            frames: engine.frames(),
        }
    }

    // The state an admission started from, its fault's count added: a bound replica and a result of none.
    fn faulted(&self, seeded: &Json) -> Json {
        let results = self.state.get("results").unwrap();
        let results = results.get("rp_0000000000000000000000000000000a").unwrap();
        let digest = results.as_array().unwrap()[0].get("digest").and_then(Json::as_str).unwrap();
        let counted = format!(
            r#"{{"replicas": {{"rp_0000000000000000000000000000000a": {{"account": "A", "lastN": 0}}}},
                "results": {{"rp_0000000000000000000000000000000a": [{{"n": 1, "digest": "{digest}", "result": null, "faults": 1}}]}}}}"#
        );
        let counted = Json::parse(counted.as_bytes()).unwrap();

        let mut sections: BTreeMap<Box<str>, Json> = BTreeMap::new();
        for state in [seeded, &counted] {
            sections.extend(state.as_object().unwrap().members().iter().cloned());
        }
        Json::Object(Object::new(sections))
    }
}

// How an operation ends with each statement broken in turn, then sent again; like endings are told once.
async fn endings(stores: &InPostgres, operation: &OperationBudget, broken: Break) -> String {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let file = corpus.read(operation.file()).unwrap();
    let mut vectors = file.vectors().unwrap().iter();
    let vector = vectors.find(|vector| vector.name() == operation.entry()).unwrap();
    let probe = ProbeAdmission::new(&file, vector).unwrap();
    let vector = AdmitVector::new(&file, vector).unwrap();

    let engine = vector.engine(&probe, stores).await.unwrap();
    let seeded = engine.state(ServerClock::new(0, 0).unwrap()).await.unwrap().to_json().unwrap();
    let unbroken = Admission::new(&vector, &engine, 0).await;
    let faulted = unbroken.faulted(&seeded);

    let engine = vector.engine(&probe, stores).await.unwrap();
    let later = Admission::new(&vector, &engine, 1_000_000).await;

    let mut endings: Vec<String> = Vec::new();
    for k in 1..=operation.statements() {
        let engine = vector.engine(&probe, stores).await.unwrap();
        stores.relay().break_at(k, broken);
        let first = Admission::new(&vector, &engine, 0).await;
        let next = Admission::new(&vector, &engine, 1_000_000).await;

        let answer = if first.answer == unbroken.answer {
            "answered"
        } else {
            &first.answer
        };
        let left = match &first.state {
            state if *state == seeded => "nothing left",
            state if *state == faulted => "its fault counted",
            state if *state == unbroken.state => "all left",
            state => panic!("{} {k} left {state:?}", operation.operation()),
        };
        let went_on = match &next {
            next if *next == later => "done",
            next if next.answer == unbroken.answer && next.state == first.state => "replayed",
            next => panic!("{} {k}, then {next:?}", operation.operation()),
        };

        let published = first.frames.len();
        let ending = format!("{answer}, {left}, {published} published, then {went_on}");
        if endings.last() != Some(&ending) {
            endings.push(ending);
        }
    }
    format!("{}: {}", operation.operation(), endings.join("; "))
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_failure_at_any_statement_of_an_admission_leaves_only_its_faults_count_and_the_next_goes_on()
 {
    with_database("statement_faults", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();
        let budgets = Budgets::parse(&fs::read(BUDGETS).unwrap()).unwrap();
        let admitted = Standing::Served(StoreRunner::Vectors(VectorFamily::Admit));
        let admissions = || {
            let operations = budgets.operations().iter();
            operations.filter(|operation| LEDGER.standing(operation.file()) == Some(admitted))
        };

        let mut transient = Vec::new();
        for operation in admissions() {
            transient.push(endings(&stores, operation, Break::Failed("40P01")).await);
        }
        let mut faulted = Vec::new();
        for operation in admissions() {
            faulted.push(endings(&stores, operation, Break::Failed("XX000")).await);
        }

        // A refusal rolls back what it locked, and stands though that rollback fails.
        assert_eq!(
            transient,
            [
                "admit a create: transient, nothing left, 0 published, then done",
                "admit a create that opens a scope: transient, nothing left, 0 published, then done",
                "admit an update: transient, nothing left, 0 published, then done",
                "admit a text: transient, nothing left, 0 published, then done",
                "admit a delete and its cascade: transient, nothing left, 0 published, then done",
                "admit a delete that closes its scopes: transient, nothing left, 0 published, then done",
                "admit a command: transient, nothing left, 0 published, then done",
                "admit a command into another scope: transient, nothing left, 0 published, then done",
                "admit a restore: transient, nothing left, 0 published, then done",
                "admit an inverse: transient, nothing left, 0 published, then done",
                "refuse a shape: transient, nothing left, 0 published, then done",
                "refuse under locks: transient, nothing left, 0 published, then done; \
                 answered, all left, 0 published, then done; \
                 transient, nothing left, 0 published, then done",
            ]
        );
        assert_eq!(
            faulted,
            [
                "admit a create: fault 1, its fault counted, 0 published, then done",
                "admit a create that opens a scope: fault 1, its fault counted, 0 published, then done",
                "admit an update: fault 1, its fault counted, 0 published, then done",
                "admit a text: fault 1, its fault counted, 0 published, then done",
                "admit a delete and its cascade: fault 1, its fault counted, 0 published, then done",
                "admit a delete that closes its scopes: fault 1, its fault counted, 0 published, then done",
                "admit a command: fault 1, its fault counted, 0 published, then done",
                "admit a command into another scope: fault 1, its fault counted, 0 published, then done",
                "admit a restore: fault 1, its fault counted, 0 published, then done",
                "admit an inverse: fault 1, its fault counted, 0 published, then done",
                "refuse a shape: fault 1, its fault counted, 0 published, then done",
                "refuse under locks: fault 1, its fault counted, 0 published, then done; \
                 answered, all left, 0 published, then done; \
                 fault 1, its fault counted, 0 published, then done",
            ]
        );
        stores.close().await;
    })
    .await;
}

// An unanswered commit has left everything, and the next push is answered from it.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_connection_lost_at_any_statement_leaves_nothing_until_the_commit_and_the_next_goes_on() {
    with_database("statements_lost", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();
        let budgets = Budgets::parse(&fs::read(BUDGETS).unwrap()).unwrap();

        let mut lost = Vec::new();
        for name in ["admit a command into another scope", "refuse under locks"] {
            let mut operations = budgets.operations().iter();
            let operation = operations.find(|operation| operation.operation() == name).unwrap();
            lost.push(endings(&stores, operation, Break::Lost).await);
            lost.push(endings(&stores, operation, Break::Unanswered).await);
        }

        assert_eq!(
            lost,
            [
                "admit a command into another scope: transient, nothing left, 0 published, then done",
                "admit a command into another scope: transient, nothing left, 0 published, then done; \
                 transient, all left, 0 published, then replayed",
                "refuse under locks: transient, nothing left, 0 published, then done; \
                 answered, all left, 0 published, then done; \
                 transient, nothing left, 0 published, then done",
                "refuse under locks: transient, nothing left, 0 published, then done; \
                 answered, all left, 0 published, then done; \
                 transient, nothing left, 0 published, then done; \
                 transient, all left, 0 published, then done",
            ]
        );
        stores.close().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_statement_broken_anywhere_in_a_push_of_three_more_days_costs_one_more_push() {
    with_database("push_statements", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();
        let state = Json::parse(
            br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        );
        let server = ProbeServer::new(&stores, &state.unwrap()).await.unwrap();
        let first_day = sent_days(1, 0);
        let first_day = SentRequest::new(&first_day).unwrap();
        server.push(&first_day, PushLimits::new(), Cuts::new()).await.unwrap();
        let pushed_once = server.state().await.unwrap();

        let three_more = sent_days(4, 1);
        let three_more = SentRequest::new(&three_more).unwrap();
        CorpusStore::<MemoryProbeTables>::take_statements(&stores).await.unwrap();
        let answer = server.push(&three_more, PushLimits::new(), Cuts::new()).await.unwrap();
        let statements = CorpusStore::<MemoryProbeTables>::take_statements(&stores).await.unwrap();
        let pushed_twice = server.state().await.unwrap();

        let mut unheard = Vec::new();
        for broken in [Break::Failed("40P01"), Break::Failed("XX000"), Break::Lost, Break::Unanswered] {
            let mut answered_alike = 0;
            for k in 1..=statements {
                let server = ProbeServer::new(&stores, &pushed_once).await.unwrap();
                stores.relay().break_at(k, broken);
                let first = server.push(&three_more, PushLimits::new(), Cuts::new()).await;
                let next = server.push(&three_more, PushLimits::new(), Cuts::new()).await;

                assert_eq!(next.as_ref(), Ok(&answer), "{broken:?} {k}, after {first:?}");
                assert_eq!(server.state().await.as_ref(), Ok(&pushed_twice), "{broken:?} {k}");
                answered_alike += usize::from(first.as_ref() == Ok(&answer));
            }
            unheard.push(answered_alike);
        }

        // Unheard: the three that prune what it acknowledges.
        assert_eq!(unheard, [3, 3, 3, 3]);
        stores.close().await;
    })
    .await;
}

// John Doe's call that adds two cards, made at `now`: its answer, and what it has left by then.
async fn called(
    engine: &CorpusEngine<'_, InPostgres, ProbeRules, ProbeCommands, ProbeInverses>,
    now: u64,
) -> String {
    let john = AccountId::new("John Doe").unwrap();
    let scope = ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(&john)).unwrap();
    let card_type = engine.engine().binding().registry().type_decl("card").unwrap().id();
    let args = Json::parse(br#"{"title": "Big task"}"#).unwrap();
    let cards = ["card0001", "card0002"].map(|id| {
        let card = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "{id}", "born": null,
                "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
        );
        Json::parse(card.as_bytes()).unwrap()
    });

    engine.wall().set(EpochMs::new(now).unwrap());
    let admits = InOrder::new(FixedIntent::new(&cards[0])).then(FixedIntent::new(&cards[1]));
    let answer = engine.engine().call(&john, Some("req-1"), "add", &args, &admits).await;
    let answer = match answer {
        Ok(answer) if answer.is_refused() => "refused",
        Ok(_) => "ok",
        Err(CallError::Transient(_)) => "transient",
        Err(CallError::Unrecorded { .. }) => "unrecorded",
        Err(CallError::Fenced) => "fenced",
    };

    let left = engine.state(ServerClock::new(0, 0).unwrap()).await.unwrap();
    let left = left.store().snapshot().unwrap();
    let cards = left.rows().find_by_type(&scope, card_type).len();
    let request = match left.requests().all().next().map(Request::state) {
        Some(RequestState::Running) => "a running request",
        Some(RequestState::Done(_)) => "a done request",
        None => "no request",
    };
    let published = engine.frames().len();
    format!("{answer}, {cards} cards, {request}, {published} published")
}

// How that call ends with each statement broken in turn, then made again past its lease.
async fn call_endings(stores: &InPostgres, broken: Break) -> Vec<String> {
    let state = Json::parse(
        br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
    )
    .unwrap();

    let engine = CorpusEngine::probe(stores, &state, EpochMs::ZERO).await.unwrap();
    CorpusStore::<MemoryProbeTables>::take_statements(stores).await.unwrap();
    called(&engine, 1_000_000).await;
    let statements = CorpusStore::<MemoryProbeTables>::take_statements(stores).await.unwrap();

    let mut endings: Vec<(RangeInclusive<usize>, String)> = Vec::new();
    for k in 1..=statements {
        let engine = CorpusEngine::probe(stores, &state, EpochMs::ZERO).await.unwrap();
        stores.relay().break_at(k, broken);
        let first = called(&engine, 1_000_000).await;
        let next = called(&engine, 1_200_000).await;

        let ending = format!("{first}, then {next}");
        match endings.last_mut() {
            Some((range, same)) if *same == ending => *range = *range.start()..=k,
            Some(_) | None => endings.push((k..=k, ending)),
        }
    }
    endings.iter().map(|(range, ending)| format!("{range:?}: {ending}")).collect()
}

// Its parts commit one by one and its end comes last, so a fault refuses it over the parts that stand.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_call_broken_at_any_statement_ends_past_its_lease_with_each_part_once_or_refused_for_good()
 {
    with_database("call_statements", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        let transient = call_endings(&stores, Break::Failed("40P01")).await;
        let faulted = call_endings(&stores, Break::Failed("XX000")).await;
        let lost = call_endings(&stores, Break::Lost).await;
        let unanswered = call_endings(&stores, Break::Unanswered).await;

        assert_eq!(
            transient,
            [
                "1..=10: transient, 0 cards, no request, 0 published, then ok, 2 cards, a done request, 2 published",
                "11..=20: transient, 1 cards, a running request, 1 published, then ok, 2 cards, a done request, 2 published",
                "21..=24: ok, 2 cards, a running request, 2 published, then ok, 2 cards, a done request, 2 published",
            ]
        );
        assert_eq!(
            faulted,
            [
                "1..=10: refused, 0 cards, a done request, 0 published, then refused, 0 cards, a done request, 0 published",
                "11..=20: refused, 1 cards, a done request, 1 published, then refused, 1 cards, a done request, 1 published",
                "21..=24: ok, 2 cards, a running request, 2 published, then ok, 2 cards, a done request, 2 published",
            ]
        );
        assert_eq!(lost, transient);
        assert_eq!(
            unanswered,
            [
                "1..=9: transient, 0 cards, no request, 0 published, then ok, 2 cards, a done request, 2 published",
                "10..=10: transient, 1 cards, a running request, 0 published, then ok, 2 cards, a done request, 1 published",
                "11..=19: transient, 1 cards, a running request, 1 published, then ok, 2 cards, a done request, 2 published",
                "20..=20: transient, 2 cards, a running request, 1 published, then ok, 2 cards, a done request, 1 published",
                "21..=23: ok, 2 cards, a running request, 2 published, then ok, 2 cards, a done request, 2 published",
                "24..=24: ok, 2 cards, a done request, 2 published, then ok, 2 cards, a done request, 2 published",
            ]
        );
        stores.close().await;
    })
    .await;
}
