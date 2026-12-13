use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::FutureExt;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, Executor, PgConnection, PgPool};
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ProductName, ScopeKey};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_server::ports::store::{RowWrite, ScopeHead};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixStream};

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

// A relay to the test server that counts the server's ReadyForQuery messages: one per round trip.
pub struct RoundTrips {
    options: PgConnectOptions,
    count: Arc<AtomicUsize>,
}

impl RoundTrips {
    // Listens on a local port, relaying each connection unencrypted to the server `upstream` names.
    pub async fn new(upstream: &PgConnectOptions) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(AtomicUsize::new(0));

        let mut relayed_url = upstream.to_url_lossy();
        relayed_url.set_host(Some("127.0.0.1")).unwrap();
        relayed_url.set_port(Some(port)).unwrap();
        let options =
            PgConnectOptions::from_url(&relayed_url).unwrap().ssl_mode(PgSslMode::Disable);

        let upstream = upstream.clone();
        let counted = Arc::clone(&count);
        tokio::spawn(async move {
            loop {
                let (client, _) = listener.accept().await.unwrap();
                let (mut client_reads, mut client_writes) = client.into_split();

                let mut server_reads: Box<dyn AsyncRead + Unpin + Send>;
                let mut server_writes: Box<dyn AsyncWrite + Unpin + Send>;
                match upstream.get_socket() {
                    Some(directory) => {
                        let socket = directory.join(format!(".s.PGSQL.{}", upstream.get_port()));
                        let (reads, writes) =
                            UnixStream::connect(socket).await.unwrap().into_split();
                        server_reads = Box::new(reads);
                        server_writes = Box::new(writes);
                    }
                    None => {
                        let address = (upstream.get_host(), upstream.get_port());
                        let (reads, writes) =
                            TcpStream::connect(address).await.unwrap().into_split();
                        server_reads = Box::new(reads);
                        server_writes = Box::new(writes);
                    }
                }

                tokio::spawn(async move {
                    tokio::io::copy(&mut client_reads, &mut server_writes).await
                });

                let counted = Arc::clone(&counted);
                tokio::spawn(async move {
                    let mut header = [0; 5];
                    while server_reads.read_exact(&mut header).await.is_ok() {
                        let length =
                            u32::from_be_bytes([header[1], header[2], header[3], header[4]]);
                        let mut body = vec![0; length as usize - 4];
                        server_reads.read_exact(&mut body).await.unwrap();

                        if header[0] == b'Z' {
                            counted.fetch_add(1, Ordering::SeqCst);
                        }
                        client_writes.write_all(&header).await.unwrap();
                        client_writes.write_all(&body).await.unwrap();
                    }
                });
            }
        });

        Self { options, count }
    }

    // Where a store connects to be counted.
    pub fn options(&self) -> &PgConnectOptions {
        &self.options
    }

    // The round trips since the last take.
    pub fn take(&self) -> usize {
        self.count.swap(0, Ordering::SeqCst)
    }

    // The round trips since the last take, once the pool holds all its connections idle again.
    pub async fn take_once_released(&self, pool: &PgPool) -> usize {
        while pool.num_idle() < pool.size() as usize {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        self.take()
    }
}
