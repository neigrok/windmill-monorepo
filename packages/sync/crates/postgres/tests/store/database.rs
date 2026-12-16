use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::process;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection, PgPool};
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ProductName, ScopeKey, TreeId};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_server::access::{Reader, Writable};
use sync_server::ports::store::{RowWrite, ScopeHead};

// A migrated database beside SYNC_TEST_DATABASE_URL's for one test, dropped even if it fails.
pub async fn with_store(test_name: &str, test: impl AsyncFnOnce(PgStore, PgPool)) {
    with_registry_store(test_name, probe_registry(), test).await;
}

// As `with_store`, over a store that reads its rows by the registry given.
pub async fn with_registry_store(
    test_name: &str,
    registry: Arc<Registry>,
    test: impl AsyncFnOnce(PgStore, PgPool),
) {
    let maintenance: PgConnectOptions = env::var("SYNC_TEST_DATABASE_URL")
        .expect("SYNC_TEST_DATABASE_URL names the database to create test databases beside")
        .parse()
        .unwrap();
    let name = format!("sync_pg_test_{test_name}_{}", process::id());
    let mut admin = PgConnection::connect_with(&maintenance).await.unwrap();

    let outcome = AssertUnwindSafe(async {
        admin.execute(AssertSqlSafe(format!("create database {name}"))).await.unwrap();
        let options = maintenance.clone().database(&name);
        let store = PgStore::new(options, PgPoolOptions::new(), registry);
        let pool = store.pool().clone();
        migrate(&pool).await.unwrap();

        test(store, pool.clone()).await;
        pool.close().await;
    })
    .catch_unwind()
    .await;

    let drop = format!("drop database if exists {name} with (force)");
    admin.execute(AssertSqlSafe(drop)).await.unwrap();
    if let Err(panic) = outcome {
        resume_unwind(panic);
    }
}

pub fn probe_registry() -> Arc<Registry> {
    let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
    let document = Json::parse(document).unwrap();
    Arc::new(Registry::load(&document).unwrap())
}

// The probe's laps revivable, with a slot serial over a label of any length, and legs as laps were.
pub fn serial_registry() -> Arc<Registry> {
    let document = include_str!("../../../../../api-contract/sync/probe.registry.json");
    let lap_start = document.find("    {\n      \"type\": \"lap\",").unwrap();
    let lap_end = lap_start + document[lap_start..].find("\n    },").unwrap() + "\n    }".len();
    let probe_lap = &document[lap_start..lap_end];

    let weight = r#""weight": { "kind": "lww", "writer": "client", "domain": { "type": "number", "min": -500, "max": 500, "quantum": 0.01 } }"#;
    let label = r#""label": { "kind": "lww", "writer": "client", "unit": "chars", "max": 100000, "domain": { "type": "string", "nullable": true } }"#;
    let slot = r#""slot": { "kind": "serial", "writer": "server", "serialNext": ["label"] }"#;
    let labelled_lap = probe_lap.replacen(
        weight,
        &format!("{weight},\n        {label},\n        {slot}"),
        1,
    );
    assert_ne!(
        labelled_lap, probe_lap,
        "the probe's laps are declared as read here"
    );

    let leg = labelled_lap.replacen(r#""type": "lap""#, r#""type": "leg""#, 1);
    let lap = labelled_lap.replacen(
        "\"revivable\": false,\n      \"deadRows\": \"spent\",",
        "\"revivable\": true,\n      \"deadRows\": \"keep\",",
        1,
    );
    assert_ne!(lap, labelled_lap, "the probe's laps are spent when dead");

    let document = document.replacen(probe_lap, &format!("{lap},\n{leg}"), 1);
    let document = Json::parse(document.as_bytes()).unwrap();
    Arc::new(Registry::load(&document).unwrap())
}

// `sync.row_serials` whole, each entry's group named by the next values whose sha256 it holds.
pub async fn row_serials_table(pool: &PgPool, nexts: &[&str]) -> Vec<String> {
    sqlx::query_scalar(
        "select s.key || ' ' || v.type || ' ' || convert_from(v.id, 'UTF8') || ' ' || v.field
                || ' ' || v.serial || ' of ' || coalesce(g.next, encode(v.grp, 'hex'))
         from sync.row_serials v
         join sync.scopes s on s.id = v.scope_id
         left join (select distinct unnest($1::text[])) as g(next)
           on v.grp = sha256(convert_to(g.next, 'UTF8'))
         order by s.key, v.type, v.id, v.field",
    )
    .bind(nexts)
    .fetch_all(pool)
    .await
    .unwrap()
}

pub fn probe_scope(account: &str) -> ScopeHead {
    let account = AccountId::new(account).unwrap();
    ScopeHead::product(account, ProductName::new("probe").unwrap())
}

// A tree as its account's board of that id creates it.
pub fn probe_tree(account: &str, id: &str) -> ScopeHead {
    let product = probe_scope(account);
    let board = probe_registry().type_id("board").unwrap();
    let id = TreeId::new(id).unwrap();
    ScopeHead::tree(id, product.owner().clone(), product.key().clone(), board).unwrap()
}

// A product's scope or an alive tree, as its owner may lock it.
pub fn writable(head: &ScopeHead) -> Writable {
    Reader::new(Some(head.owner())).writable(head.key(), Some(head)).unwrap()
}

// A row as a server state writes it, in the scope.
pub fn row_write(registry: &Registry, scope: &ScopeKey, row: &str) -> RowWrite {
    let row = Row::decode(registry, &Json::parse(row.as_bytes()).unwrap()).unwrap();
    RowWrite::new(scope.clone(), &row)
}

// Waits until so many of the database's sessions wait on a lock: a racing statement has blocked.
pub async fn wait_for_lock_waiters(pool: &PgPool, waiters: i64) {
    for _ in 0..1000 {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity
             where datname = current_database() and wait_event_type = 'Lock'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if waiting == waiters {
            return;
        }

        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    panic!("{waiters} sessions never waited on a lock");
}
