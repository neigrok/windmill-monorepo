use std::path::PathBuf;
use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::families::state::{StateProduct, round_trips, server_states};
use sync_core::jcs::Canonical;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_probe::postgres::MIGRATOR;

use crate::database::with_database;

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
        let mut mismatched = Vec::new();
        for path in corpus.files().unwrap() {
            let file = corpus.read(&path).unwrap();
            let written_states = server_states(&file);
            if written_states.is_empty() {
                continue;
            }

            let product = StateProduct::new(file.path());
            let registry = product.registry().unwrap();
            let store = PgStore::new(options.clone(), PgPoolOptions::new(), Arc::clone(&registry));
            for written in written_states {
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
                    product.round_trip_postgres(&registry, &store, written.state()).await;

                round_trips += 1;
                if answered != expected {
                    let entry = written.entry().as_str();
                    mismatched.push(format!("{} {entry}: {answered}", path.as_str()));
                }
            }
            store.pool().close().await;
        }

        assert_eq!(mismatched, Vec::<String>::new());
        assert_eq!(round_trips, 2033);
    })
    .await;
}
