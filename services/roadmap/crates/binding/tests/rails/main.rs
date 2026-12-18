#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::Arc;

use binding::binding::RoadmapBinding;
use sync_conformance::families::admit::AdmitVector;
use sync_conformance::families::sent::{SentIntent, Unanswered};
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::seq::IntentNumber;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::state::{KeptSection, ServerState, StateObject};
use sync_server::admission::gates::Gates;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::engine::{Engine, EngineClock};
use sync_server::errors::AdmitError;
use sync_server::ports::clock::Clock;
use sync_server::ports::product::Origin;
use sync_server::ports::publisher::Publisher;
use sync_server::runtimes::InlineRuntime;

// One admit vector of the rails corpus over a store: the answer and the state left, as the vector writes them.
async fn admit<C: CorpusStore<KeptSection>>(stores: &C, vector: &Json) -> Json {
    let input = vector.get("input").unwrap();
    let origin = input.get("origin").unwrap();
    let caller = AccountId::new(origin.get("account").unwrap().as_str().unwrap()).unwrap();
    let sent_origin = match origin.get("kind").unwrap().as_str().unwrap() {
        "server" => Origin::Server { request: None },
        _ => Origin::Replica {
            replica: ReplicaId::new(origin.get("replica").unwrap().as_str().unwrap()).unwrap(),
            n: IntentNumber::parse(origin.get("n").unwrap()).unwrap(),
        },
    };
    let server_now = EpochMs::parse(input.get("serverNow").unwrap()).unwrap();

    let binding = RoadmapBinding::new().unwrap();
    let registry = Arc::clone(binding.registry());
    let seeded =
        ServerState::<KeptSection>::seeded(input.get("state").unwrap(), Arc::clone(&registry))
            .unwrap();
    let clock = *seeded.clock();
    let store = stores.seed(seeded).await.unwrap();

    let wall = Arc::new(MemoryClock::new(server_now));
    let engine = Engine::new(
        store,
        binding.into_binding(),
        EngineClock::new(clock, Arc::clone(&wall) as Arc<dyn Clock>),
        Gates::new(Arc::new(MemoryKeyHash::new())),
        Arc::new(MemoryEntropy::new()),
        Arc::new(MemoryPublisher::new()) as Arc<dyn Publisher>,
        InlineRuntime::new(),
    )
    .unwrap();

    let admitted =
        SentIntent::new(&caller, &sent_origin, input.get("intent").unwrap()).admit(&engine).await;
    let stopped = match &admitted {
        Ok(Admitted::Answered(IntentResult::Refused(_))) => true,
        Err(Unanswered::Replica(AdmitError::Faulted { .. })) => true,
        Ok(_) | Err(_) => false,
    };

    let current = engine.clock().current();
    let expected = vector.get("expect").unwrap().get("state").and_then(|state| state.get("clock"));
    let expected = expected.and_then(|clock| {
        let clock = StateObject::new("expect.state.clock", clock).ok()?;
        ServerState::<KeptSection>::decode_clock(clock).ok()
    });
    let clock_after = match expected {
        Some(expected)
            if stopped
                && (current.ms(), current.counter()) >= (expected.ms(), expected.counter()) =>
        {
            expected
        }
        Some(_) | None => current,
    };
    let after: ServerState<KeptSection> =
        stores.state(engine.store(), clock_after as ServerClock).await.unwrap();

    let dumped = after.to_json().unwrap();
    let mut sections: BTreeMap<Box<str>, Json> = dumped
        .as_object()
        .unwrap()
        .members()
        .iter()
        .filter(|(name, _)| !matches!(&**name, "replicas" | "results" | "product"))
        .cloned()
        .collect();
    for name in ["replicas", "results"] {
        if let Some(section) = input.get("state").unwrap().get(name) {
            sections.insert(Box::from(name), section.clone());
        }
    }

    let (answer_name, answer) = AdmitVector::answer(&admitted);
    let answer = BTreeMap::from([
        (answer_name, answer),
        (Box::from("state"), Json::Object(Object::new(sections))),
    ]);
    Json::Object(Object::new(answer))
}

// Every vector of the corpus over the store, the names of those it does not reproduce.
async fn claim<C: CorpusStore<KeptSection>>(stores: &C) -> Vec<String> {
    let corpus =
        include_bytes!("../../../../../../packages/api-contract/roadmap/sync/corpus/admit.json");
    let vectors = Json::parse(corpus).unwrap();

    let mut failed = Vec::new();
    for vector in vectors.as_array().unwrap() {
        let answered = admit(stores, vector).await;
        let expected = vector.get("expect").unwrap();
        if Canonical::new(&answered).as_str() != Canonical::new(expected).as_str() {
            failed.push(vector.get("name").unwrap().as_str().unwrap().to_owned());
        }
    }
    failed
}

#[tokio::test]
async fn the_rails_corpus_answers_and_leaves_its_state_on_the_memory_store_but_for_dead_wearers() {
    let failed = claim(&InMemory).await;

    assert_eq!(
        failed,
        [
            "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none"
        ]
    );
}

#[cfg(postgres_tests)]
#[tokio::test]
async fn the_rails_corpus_answers_and_leaves_its_state_on_postgres_but_for_dead_wearers() {
    use std::env;
    use std::panic::{AssertUnwindSafe, resume_unwind};
    use std::process;

    use futures_util::FutureExt;
    use sqlx::postgres::PgConnectOptions;
    use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
    use sync_conformance::postgres::InPostgres;

    let maintenance: PgConnectOptions =
        env::var("ROADMAP_TEST_DATABASE_URL").unwrap().parse().unwrap();
    let name = format!("roadmap_pg_test_rails_{}", process::id());
    let mut admin = PgConnection::connect_with(&maintenance).await.unwrap();
    admin.execute(AssertSqlSafe(format!("create database {name}"))).await.unwrap();

    let claimed = AssertUnwindSafe(async {
        let registry = Arc::clone(RoadmapBinding::new().unwrap().registry());
        let stores = InPostgres::new(&maintenance.clone().database(&name), registry).await.unwrap();
        let failed = claim(&stores).await;
        stores.close().await;
        failed
    })
    .catch_unwind()
    .await;

    let drop = format!("drop database if exists {name} with (force)");
    admin.execute(AssertSqlSafe(drop)).await.unwrap();
    let failed = match claimed {
        Ok(failed) => failed,
        Err(panic) => resume_unwind(panic),
    };
    assert_eq!(
        failed,
        [
            "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none"
        ]
    );
}
