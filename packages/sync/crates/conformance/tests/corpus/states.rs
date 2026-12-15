use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::families::state::{StateProduct, round_trips, server_states};
use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeKey;
use sync_core::jcs::Canonical;
use sync_memory::state::{KeptSection, ServerState};
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_probe::postgres::MIGRATOR;
use sync_server::ports::store::{Epoch, ReadTransaction, Store, Tally};

use crate::database::with_database;

// Each scope's hello reads in a store: whether it holds a visible row of any declared type, and each
// declared type's tally of its visible rows.
async fn hello_reads<S: Store>(
    store: &S,
    registry: &Registry,
    scopes: &[ScopeKey],
) -> Vec<(bool, Vec<Tally>)> {
    let types: Vec<_> = registry.types().iter().map(|declared| declared.id()).collect();
    let mut read = store.read().await.unwrap();

    let mut reads = Vec::new();
    for scope in scopes {
        let holds = read.holds_visible(scope, &types).await.unwrap();
        let mut tallies = Vec::new();
        for type_id in &types {
            tallies.push(read.tally_visible(scope, *type_id).await.unwrap());
        }
        reads.push((holds, tallies));
    }
    reads
}

#[test]
fn every_server_state_in_the_corpus_round_trips_through_the_memory_store() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));

    let mut carrying = Vec::new();
    let mut mismatched = Vec::new();
    for path in corpus.files().unwrap() {
        let file = corpus.read(&path).unwrap();
        let trips = round_trips(&file).unwrap();
        if !trips.is_empty() {
            carrying.push(path.as_str().to_string());
        }

        let failing = trips.iter().filter(|trip| !trip.holds());
        mismatched
            .extend(failing.map(|trip| format!("{} {}", path.as_str(), trip.entry().as_str())));
    }

    assert_eq!(mismatched, Vec::<String>::new());
    assert_eq!(
        carrying,
        [
            "admit/access.json",
            "admit/caps.json",
            "admit/check.json",
            "admit/commands.json",
            "admit/cross-scope.json",
            "admit/guards.json",
            "admit/identity.json",
            "admit/lifecycle.json",
            "admit/record-bound.json",
            "admit/references.json",
            "admit/requests.json",
            "admit/restore.json",
            "admit/scoped-receipts.json",
            "admit/serial.json",
            "admit/server-stamps.json",
            "admit/shape.json",
            "admit/text.json",
            "gym/admit.json",
            "journal/admit.json",
            "live/death.json",
            "protocol/hello.jsonl",
            "protocol/join.jsonl",
            "protocol/live.jsonl",
            "protocol/pull.jsonl",
            "protocol/push.jsonl",
            "protocol/skew.jsonl",
            "protocol/whole.jsonl",
            "pull/hello.json",
            "pull/serve.json",
            "push/serve.json",
            "roadmap/admit.json",
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn every_server_state_in_the_corpus_round_trips_through_postgres() {
    with_database("corpus_states", async |options, pool| {
        migrate(&pool).await.unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));

        let mut round_trips = 0;
        let mut visible_tallies = 0;
        let mut mismatched = Vec::new();
        for path in corpus.files().unwrap() {
            let file = corpus.read(&path).unwrap();
            let written_states = server_states(&file).unwrap();
            if written_states.is_empty() {
                continue;
            }

            let mut stores: BTreeMap<StateProduct, (Arc<Registry>, PgStore)> = BTreeMap::new();
            for written in written_states {
                let (registry, store) =
                    stores.entry(written.product().clone()).or_insert_with(|| {
                        let registry = written.product().registry().unwrap();
                        let store = PgStore::new(
                            options.clone(),
                            PgPoolOptions::new(),
                            Arc::clone(&registry),
                        );
                        (registry, store)
                    });
                sqlx::raw_sql(
                    "delete from sync.row_serials; delete from sync.rows;
                     delete from sync.text_revisions;
                     delete from sync.scopes; delete from sync.meta; delete from sync.accounts;
                     delete from sync.replicas; delete from sync.results; delete from sync.requests;
                     delete from probe.receipts; delete from probe.copies;
                     delete from probe.branches",
                )
                .execute(&pool)
                .await
                .unwrap();

                let expected = Canonical::new(written.state()).as_str().to_string();
                let answered =
                    written.product().round_trip_postgres(registry, store, written.state()).await;

                round_trips += 1;
                if answered != expected {
                    let entry = written.entry().as_str();
                    mismatched.push(format!("{} {entry}: {answered}", path.as_str()));
                }

                let seeded = ServerState::<KeptSection>::seeded(written.state(), registry.clone());
                let seeded = seeded.unwrap();
                let tables = seeded.store().snapshot().unwrap();
                let scopes: Vec<ScopeKey> = tables.rows().scope_keys().cloned().collect();
                let in_memory = hello_reads(seeded.store(), registry, &scopes).await;
                let in_postgres = hello_reads(store, registry, &scopes).await;

                let dumped = store.read().await.unwrap().find_all().await.unwrap();
                let mut dumped_tables =
                    Tables::new(Epoch::new("ep-1"), AccountTable::default(), ());
                dumped_tables.apply(&dumped);
                let dumped_store = MemoryStore::new(dumped_tables);
                let in_dump = hello_reads(&dumped_store, registry, &scopes).await;

                let tallies = in_postgres.iter().flat_map(|(_, tallies)| tallies);
                visible_tallies += tallies.filter(|tally| tally.count() > 0).count();
                if in_postgres != in_memory || in_dump != in_memory {
                    let entry = written.entry().as_str();
                    let differing = format!(
                        "hello reads {in_postgres:?}, dumped {in_dump:?}, for {in_memory:?}"
                    );
                    mismatched.push(format!("{} {entry}: {differing}", path.as_str()));
                }
            }
            for (_, store) in stores.values() {
                store.pool().close().await;
            }
        }

        assert_eq!(mismatched, Vec::<String>::new());
        assert_eq!(round_trips, 2081);
        assert_eq!(visible_tallies, 10202);
    })
    .await;
}
