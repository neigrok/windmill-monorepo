use std::collections::BTreeMap;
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
use sync_core::json::{Json, Object};
use sync_memory::store::finished;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_server::ports::store::Store;

use crate::database::with_database;

// The reference, whose answer to the `at`-th push since its last seed comes back with one member more.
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
            Step::Call { .. }
            | Step::Pull { .. }
            | Step::Hello { .. }
            | Step::Dump
            | Step::Digests => {
                return Ok(answer);
            }
        }
        if self.pushes != self.at {
            return Ok(answer);
        }

        let Json::Object(members) = answer else {
            return Ok(answer);
        };
        let mut members: BTreeMap<Box<str>, Json> =
            members.into_members().into_vec().into_iter().collect();
        members.insert("planted".into(), Json::Bool(true));
        Ok(Json::Object(Object::new(members)))
    }

    async fn finish(&mut self) -> Result<(), ServerFault> {
        self.reference.finish().await
    }
}

// Each seed's steps over a store of its own, timed; a disagreement fails the test with all it holds.
async fn run_seeds<C>(stores: &C, seeds: &[u64], steps: usize) -> Ran
where
    C: CorpusStore<MemoryProbeTables, Store: Store<Write: ProbeTables>>,
{
    let started = Instant::now();
    let mut ran = Ran::default();
    for seed in seeds {
        let reference = ReferenceServer::start().unwrap();
        let registry = load_probe_registry().unwrap();
        let mut differential = Differential::new(reference, RustServer::new(stores), registry);

        let answered = differential.run(*seed, steps).await;

        ran = ran.merge(answered.unwrap_or_else(|stopped| panic!("{stopped}")));
    }

    println!(
        "{} seeds of {steps} steps in {:?}",
        seeds.len(),
        started.elapsed()
    );
    ran
}

#[test]
fn the_rust_server_answers_every_step_as_the_reference_over_the_memory_store() {
    let ran = finished(run_seeds(
        &InMemory,
        &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
        400,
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
            "push unauthenticated",
            "push upgrade-required",
            "text merged",
            "the Rust clock ahead after a refusal"
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn the_rust_server_answers_every_step_as_the_reference_over_postgres() {
    with_database("differential", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        let ran = run_seeds(&stores, &[4, 12, 30], 400).await;

        let outcomes: Vec<&str> = ran.outcomes().keys().map(String::as_str).collect();
        assert_eq!(
            outcomes,
            [
                "call ok",
                "call ok with a scoped receipt",
                "call ok with a write map",
                "call refused cap",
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
                "push unauthenticated",
                "push upgrade-required",
                "text merged",
                "the Rust clock ahead after a refusal"
            ]
        );

        stores.close().await;
    })
    .await;
}

#[test]
fn a_reference_answer_changed_on_one_step_fails_the_run_at_that_step_with_its_shortest_prefix() {
    let planted = Planted::new(ReferenceServer::start().unwrap(), 3);
    let registry = load_probe_registry().unwrap();
    let mut differential = Differential::new(planted, RustServer::new(&InMemory), registry);

    let stopped = finished(differential.run(7, 100)).unwrap_err();

    let Stopped::Disagreed(disagreement) = stopped else {
        panic!("the planted answer disagrees: {stopped}");
    };
    let ops: Vec<&str> = disagreement.prefix().iter().map(Step::op).collect();
    assert_eq!(
        (
            disagreement.seed(),
            disagreement.step(),
            disagreement.compared()
        ),
        (7, 3, Compared::Answer)
    );
    assert_eq!(ops, ["seed", "push", "push", "push"]);
    let Shrinking::Shrunk { from, .. } = disagreement.shrinking() else {
        panic!("a run shrinks within its time");
    };
    assert_eq!(from, 4);

    let Json::Object(rust) = disagreement.rust().clone() else {
        panic!("the Rust server answers an object");
    };
    let mut planted: BTreeMap<Box<str>, Json> =
        rust.into_members().into_vec().into_iter().collect();
    planted.insert("planted".into(), Json::Bool(true));
    assert_eq!(
        *disagreement.reference(),
        Json::Object(Object::new(planted))
    );

    let shown = disagreement.to_string();
    let heading = shown.lines().next();
    assert_eq!(
        heading,
        Some("seed 7 step 3: the servers answer it otherwise")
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
