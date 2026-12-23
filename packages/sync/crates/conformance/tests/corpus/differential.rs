use std::sync::Arc;
use std::time::Instant;

use sync_conformance::differential::reference::ReferenceServer;
use sync_conformance::differential::run::{Compared, Differential, Ran, Shrinking, Stopped};
use sync_conformance::differential::rust_server::RustServer;
use sync_conformance::differential::server::DifferentialServer;
use sync_conformance::differential::step::Step;
use sync_conformance::errors::ServerFault;
use sync_conformance::postgres::InPostgres;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::{ByteCount, PUSH_RESPONSE_MAX_BYTES};
use sync_core::number::Number;
use sync_memory::store::finished;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_server::ports::store::Store;

use crate::database::with_database;

// The reference, whose dumps hold its clock one tick on from its `at`-th push since its last seed until the next.
struct Planted {
    reference: ReferenceServer,
    pushes: usize,
    at: usize,
}

impl Planted {
    fn new(reference: ReferenceServer, at: usize) -> Self {
        Self {
            reference,
            pushes: 0,
            at,
        }
    }
}

impl DifferentialServer for Planted {
    async fn answer(&mut self, step: &Step) -> Result<Json, ServerFault> {
        let answer = self.reference.answer(step).await?;
        match step {
            Step::Seed { .. } => self.pushes = 0,
            Step::Push { .. } => self.pushes += 1,
            Step::Dump if self.pushes == self.at => {
                let clock = answer.get("state").and_then(|state| state.get("clock")).unwrap();
                let ms = clock.get("ms").and_then(Json::as_number);
                let counter = clock.get("counter").and_then(Json::as_number);
                let ms = ms.and_then(Number::safe_count).unwrap();
                let counter = counter.and_then(Number::safe_count).unwrap();

                let ticked = format!(r#"{{"counter":{},"ms":{ms}}}"#, counter + 1);
                let shown = Canonical::new(&answer);
                let planted = shown.as_str().replacen(Canonical::new(clock).as_str(), &ticked, 1);
                return Ok(Json::parse(planted.as_bytes()).unwrap());
            }
            Step::Call { .. }
            | Step::Pull { .. }
            | Step::Hello { .. }
            | Step::Dump
            | Step::Digests => {}
        }
        Ok(answer)
    }

    async fn finish(&mut self) -> Result<(), ServerFault> {
        self.reference.finish().await
    }
}

// Each seed's steps over a store of its own, timed; a disagreement fails the test with all it holds.
async fn run_seeds<C>(stores: &C, seeds: &[u64], steps: usize, push_response: ByteCount) -> Ran
where
    C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
{
    let started = Instant::now();
    let mut ran = Ran::default();
    for seed in seeds {
        let reference = ReferenceServer::start(push_response).unwrap();
        let rust = RustServer::new(stores, push_response);
        let mut differential = Differential::new(reference, rust);

        let answered = differential.run(*seed, steps).await;

        ran = ran.merge(answered.unwrap_or_else(|stopped| panic!("{stopped}")));
    }

    println!(
        "{} seeds of {steps} steps within {} bytes of push response in {:?}",
        seeds.len(),
        push_response.get(),
        started.elapsed()
    );
    ran
}

// Seed 60 is the first of the memory store's to end a run that a restore left with no start.
#[test]
fn the_rust_server_answers_every_step_as_the_reference_over_the_memory_store() {
    let ran = finished(run_seeds(
        &InMemory,
        &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 60],
        400,
        PUSH_RESPONSE_MAX_BYTES,
    ));

    let outcomes: Vec<&str> = ran.outcomes().keys().map(String::as_str).collect();
    assert_eq!(
        outcomes,
        [
            "call ok",
            "call ok with a scoped receipt",
            "call ok with a write map",
            "call refused cap",
            "call refused clock-skew",
            "call refused forbidden",
            "call refused id-spent",
            "call refused id-taken",
            "call refused invalid",
            "call refused not-found",
            "call refused parent-dead",
            "call refused record-dead",
            "call refused request-conflict",
            "call refused scope-dead",
            "call refused stale",
            "call refused unknown-record",
            "hello 200",
            "hello 401",
            "hello unauthenticated",
            "live change",
            "live death",
            "live run ended with no start",
            "pull 200",
            "pull 401",
            "pull page gone",
            "pull page not-found",
            "pull page reset",
            "pull page rows",
            "pull unauthenticated",
            "push 200",
            "push 400",
            "push 401",
            "push 409",
            "push 413",
            "push 426",
            "push account-mismatch",
            "push gap",
            "push malformed",
            "push ok",
            "push ok with a scoped receipt",
            "push ok with a write map",
            "push refused base-unknown",
            "push refused cap",
            "push refused clock-skew",
            "push refused forbidden",
            "push refused id-spent",
            "push refused id-taken",
            "push refused invalid",
            "push refused not-found",
            "push refused out-of-turn",
            "push refused parent-dead",
            "push refused record-dead",
            "push refused scope-dead",
            "push refused stale",
            "push refused too-large",
            "push refused unknown-record",
            "push replica-foreign",
            "push replica-forked",
            "push request-too-large",
            "push retry",
            "push unauthenticated",
            "push upgrade-required",
            "text merged"
        ]
    );
}

// Seed 65 is the first of PostgreSQL's to end a run that a restore left with no start.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn the_rust_server_answers_every_step_as_the_reference_over_postgres() {
    with_database("differential", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        let ran = run_seeds(&stores, &[4, 12, 30, 65], 400, PUSH_RESPONSE_MAX_BYTES).await;

        let outcomes: Vec<&str> = ran.outcomes().keys().map(String::as_str).collect();
        assert_eq!(
            outcomes,
            [
                "call ok",
                "call ok with a scoped receipt",
                "call ok with a write map",
                "call refused cap",
                "call refused clock-skew",
                "call refused forbidden",
                "call refused id-spent",
                "call refused id-taken",
                "call refused invalid",
                "call refused not-found",
                "call refused parent-dead",
                "call refused record-dead",
                "call refused request-conflict",
                "call refused scope-dead",
                "call refused stale",
                "call refused unknown-record",
                "hello 200",
                "hello 401",
                "hello unauthenticated",
                "live change",
                "live death",
                "live run ended with no start",
                "pull 200",
                "pull 401",
                "pull page gone",
                "pull page not-found",
                "pull page reset",
                "pull page rows",
                "pull unauthenticated",
                "push 200",
                "push 400",
                "push 401",
                "push 409",
                "push 413",
                "push 426",
                "push account-mismatch",
                "push gap",
                "push malformed",
                "push ok",
                "push ok with a scoped receipt",
                "push ok with a write map",
                "push refused base-unknown",
                "push refused cap",
                "push refused clock-skew",
                "push refused forbidden",
                "push refused id-spent",
                "push refused id-taken",
                "push refused invalid",
                "push refused not-found",
                "push refused out-of-turn",
                "push refused parent-dead",
                "push refused record-dead",
                "push refused scope-dead",
                "push refused stale",
                "push refused too-large",
                "push refused unknown-record",
                "push replica-foreign",
                "push replica-forked",
                "push request-too-large",
                "push retry",
                "push unauthenticated",
                "push upgrade-required",
                "text merged"
            ]
        );

        stores.close().await;
    })
    .await;
}

// At 260 bytes a batch stops after a result or two, resends replay to the stop, and a wide `ok` is refused alone.
#[test]
fn the_rust_server_stops_and_refuses_as_the_reference_under_a_shrunk_push_response_over_the_memory_store()
 {
    let ran = finished(run_seeds(
        &InMemory,
        &[13, 14, 15],
        200,
        ByteCount::new(260),
    ));

    let outcomes: Vec<&str> = ran.outcomes().keys().map(String::as_str).collect();
    assert_eq!(
        outcomes,
        [
            "call ok",
            "call ok with a write map",
            "call refused cap",
            "call refused clock-skew",
            "call refused forbidden",
            "call refused id-taken",
            "call refused invalid",
            "call refused not-found",
            "call refused parent-dead",
            "call refused request-conflict",
            "call refused scope-dead",
            "call refused too-large",
            "call refused unknown-record",
            "hello 200",
            "hello 401",
            "hello unauthenticated",
            "live change",
            "live death",
            "pull 200",
            "pull 401",
            "pull page gone",
            "pull page not-found",
            "pull page reset",
            "pull page rows",
            "pull unauthenticated",
            "push 200",
            "push 400",
            "push 401",
            "push 409",
            "push 413",
            "push 426",
            "push account-mismatch",
            "push gap",
            "push malformed",
            "push ok",
            "push ok with a scoped receipt",
            "push ok with a write map",
            "push refused base-unknown",
            "push refused cap",
            "push refused clock-skew",
            "push refused forbidden",
            "push refused id-spent",
            "push refused id-taken",
            "push refused invalid",
            "push refused not-found",
            "push refused parent-dead",
            "push refused record-dead",
            "push refused scope-dead",
            "push refused stale",
            "push refused too-large",
            "push refused unknown-record",
            "push replica-foreign",
            "push replica-forked",
            "push request-too-large",
            "push retry",
            "push retry of a stored n",
            "push unauthenticated",
            "push upgrade-required",
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn the_rust_server_stops_and_refuses_as_the_reference_under_a_shrunk_push_response_over_postgres()
 {
    with_database("differential_bound", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        let ran = run_seeds(&stores, &[31, 32], 200, ByteCount::new(260)).await;

        let outcomes: Vec<&str> = ran.outcomes().keys().map(String::as_str).collect();
        assert_eq!(
            outcomes,
            [
                "call ok",
                "call refused cap",
                "call refused forbidden",
                "call refused id-spent",
                "call refused id-taken",
                "call refused invalid",
                "call refused not-found",
                "call refused parent-dead",
                "call refused request-conflict",
                "call refused scope-dead",
                "call refused too-large",
                "call refused unknown-record",
                "hello 200",
                "hello 401",
                "hello unauthenticated",
                "live change",
                "live death",
                "pull 200",
                "pull 401",
                "pull page gone",
                "pull page not-found",
                "pull page reset",
                "pull page rows",
                "pull unauthenticated",
                "push 200",
                "push 400",
                "push 401",
                "push 409",
                "push 413",
                "push 426",
                "push account-mismatch",
                "push gap",
                "push malformed",
                "push ok",
                "push ok with a scoped receipt",
                "push ok with a write map",
                "push refused base-unknown",
                "push refused cap",
                "push refused clock-skew",
                "push refused forbidden",
                "push refused id-spent",
                "push refused id-taken",
                "push refused invalid",
                "push refused not-found",
                "push refused parent-dead",
                "push refused record-dead",
                "push refused scope-dead",
                "push refused stale",
                "push refused too-large",
                "push refused unknown-record",
                "push replica-foreign",
                "push replica-forked",
                "push request-too-large",
                "push retry",
                "push retry of a stored n",
                "push unauthenticated",
                "push upgrade-required",
                "text merged",
            ]
        );

        stores.close().await;
    })
    .await;
}

#[test]
fn a_reference_clock_one_tick_on_after_one_step_fails_the_run_at_that_step_with_its_shortest_prefix()
 {
    let planted = Planted::new(ReferenceServer::start(PUSH_RESPONSE_MAX_BYTES).unwrap(), 3);
    let rust = RustServer::new(&InMemory, PUSH_RESPONSE_MAX_BYTES);
    let mut differential = Differential::new(planted, rust);

    let stopped = finished(differential.run(7, 100)).unwrap_err();

    let Stopped::Disagreed(disagreement) = stopped else {
        panic!("the planted clock disagrees: {stopped}");
    };
    let ops: Vec<&str> = disagreement.prefix().iter().map(Step::op).collect();
    assert_eq!(
        (
            disagreement.seed(),
            disagreement.step(),
            disagreement.compared()
        ),
        (7, 3, Compared::Clock)
    );
    assert_eq!(ops, ["seed", "push", "push", "push"]);
    let Shrinking::Shrunk { from, .. } = disagreement.shrinking() else {
        panic!("a run shrinks within its time");
    };
    assert_eq!(from, 4);

    let clock = |dump: &Json| {
        let clock = dump.get("state").and_then(|state| state.get("clock")).unwrap();
        Canonical::new(clock).as_str().to_string()
    };
    assert_eq!(
        [clock(disagreement.reference()), clock(disagreement.rust())],
        [r#"{"counter":1,"ms":0}"#, r#"{"counter":0,"ms":0}"#]
    );

    let shown = disagreement.to_string();
    let heading = shown.lines().next();
    assert_eq!(
        heading,
        Some("seed 7 step 3: the servers' clocks stand apart after it")
    );
    let last_shown: Vec<&str> = shown.lines().rev().take(4).collect();
    let reference = Canonical::new(disagreement.reference());
    let rust = Canonical::new(disagreement.rust());
    assert_eq!(
        last_shown,
        [
            rust.as_str(),
            "the Rust server answers:",
            reference.as_str(),
            "the reference answers:"
        ]
    );
}
