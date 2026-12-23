use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_conformance::postgres::InPostgres;
use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_http::actions::EngineActions;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_memory::store::MemoryStore;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::postgres::MIGRATOR;
use sync_server::errors::BindingError;
use sync_server::live::hub::LiveHub;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::store::{Store, WriteTransaction};
use tokio::time::timeout;

use crate::database::with_database;
use crate::{Sent, Served, probe_engine, state};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn hello_is_answered_while_a_push_waits_for_the_engines_only_connection() {
    with_database("doors_pools", async |options: PgConnectOptions, _| {
        let binding = ProbeBinding::new().unwrap();
        let pool = || PgPoolOptions::new().max_connections(1);
        let registry = Arc::clone(binding.registry());
        let reads = PgStore::new(options.clone(), pool(), Arc::clone(&registry));
        let store = PgStore::new(options, pool(), registry);
        migrate(store.pool()).await.unwrap();
        MIGRATOR.run(store.pool()).await.unwrap();

        let accounts = state(&binding).store().snapshot().unwrap();
        InPostgres::fill(store.maintain().await.unwrap(), &accounts).await.unwrap();

        let now = EpochMs::new(1_000_000).unwrap();
        let john = AccountId::new("A").unwrap();
        let session = Session::new(SessionId::new("phone"), john, EpochMs::new(2_000_000).unwrap());
        let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(now)));
        let credentials = Arc::new(credentials.with_session("John-Doe", session));

        let engine = probe_engine(store, binding, now);
        let session_replicas = MemorySessionReplicas::new();
        let hub = Arc::new(LiveHub::new(Arc::new(MemoryClock::new(now))));
        let actions = EngineActions::new(reads, Arc::clone(&engine), credentials, session_replicas, hub);
        let actions = actions.unwrap();
        let served = Served::http1(actions, "Epoch one").await;

        let lines: Vec<(&str, &[u8])> =
            vec![("Authorization", b"Bearer John-Doe"), ("Sync-Schema", b"6")];
        let hello = Sent::get("/v1/sync/hello", lines.clone());
        let body = br#"{"replica": "rp_00000000000000000000000000000001", "account": "A", "ackThrough": 0,
            "intents": [{"n": 1, "scope": "self/probe", "gestureId": "gesture-1", "d": [{"t": "card",
                "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}}]}]}"#;
        let push = Sent::post("/v1/sync/push", lines, body);

        let held = engine.store().maintain().await.unwrap();
        let mut pushed = Box::pin(served.ask_http1(&push));
        let waited = timeout(Duration::from_millis(300), pushed.as_mut()).await;
        let greeted = timeout(Duration::from_secs(1), served.ask_http1(&hello)).await;
        held.rollback().await.unwrap();

        assert!(waited.is_err());
        let answers = [greeted.unwrap(), pushed.await];
        assert_eq!(
            answers.map(|answered| Canonical::new(&answered.json()).as_str().to_owned()),
            [
                r#"{"body":{"as":"A","composition":"probe","epoch":"Epoch one","holdings":{"probe":{"count":0,"lastWrittenAt":null}},"holdsRecords":{"probe":false},"minSchema":2,"schema":6,"serverTime":1000000},"status":200}"#,
                r#"{"body":{"as":"A","epoch":"Epoch one","lastN":1,"results":[{"n":1,"s":"ok","seq":1}],"serverTime":1000000},"status":200}"#,
            ]
        );
    })
    .await;
}

#[test]
fn a_store_that_reads_by_any_load_of_the_registry_serves_and_one_of_another_registry_is_refused_at_the_start()
 {
    let binding = ProbeBinding::new().unwrap();
    let probe = str::from_utf8(ProbeBinding::REGISTRY).unwrap();
    let done_domain = r#"{ "type": "boolean", "nullable": true } }"#;
    let defaulted_done = r#"{ "type": "boolean", "nullable": true }, "default": false }"#;
    let other_document = probe.replacen(done_domain, defaulted_done, 1);
    assert_ne!(
        other_document, probe,
        "the probe declares mark.done as this test defaults it"
    );
    let other_registry =
        Arc::new(Registry::load(&Json::parse(other_document.as_bytes()).unwrap()).unwrap());
    let second_load = Arc::clone(ProbeBinding::new().unwrap().registry());

    let started = [second_load, Arc::clone(&other_registry)].map(|registry| {
        let reads =
            MemoryStore::new(registry, state(&binding).into_store().snapshot().unwrap()).unwrap();
        let engine = probe_engine(
            state(&binding).into_store(),
            ProbeBinding::new().unwrap(),
            EpochMs::ZERO,
        );
        let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(EpochMs::ZERO)));
        let session_replicas = MemorySessionReplicas::new();
        let hub = Arc::new(LiveHub::new(Arc::new(MemoryClock::new(EpochMs::ZERO))));
        let actions =
            EngineActions::new(reads, engine, Arc::new(credentials), session_replicas, hub);
        actions.err()
    });

    let foreign = BindingError::ForeignRegistry {
        store: "probe".into(),
        foreign_registry: other_registry.fingerprint(),
        binding: "probe".into(),
        registry: binding.registry().fingerprint(),
    };
    assert_eq!(started, [None, Some(foreign)]);
}
