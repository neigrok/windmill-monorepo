use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::declarations::registry::Registry;
use sync_core::digest::Digest;
use sync_core::id::{AccountId, AccountName, ProductName, TreeId};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::credentials::MemoryCredentials;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::tables::{AccountTable, Tables};
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::postgres::MIGRATOR;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::admission::gates::{Gates, RandomKeyHash};
use sync_server::engine::{Engine, EngineClock};
use sync_server::envelope::Received;
use sync_server::ports::clock::Clock;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::store::{Account, Batch, Epoch, RowWrite, ScopeHead, Store};
use sync_server::runtimes::InlineRuntime;

use crate::errors::LatencyError;
use crate::latency::scenario::{Pins, Scenario};
use crate::postgres::InPostgres;

// John Doe's pull of his board's tree from no cursor, over PostgreSQL: the tree holds `rows` tags, more
// than a page carries, so its first page is full.
pub struct BootPage {
    engine: Engine<
        PgStore,
        ProbeRules,
        ProbeCommands,
        ProbeInverses,
        ProbeElsewhere,
        ProbeProjection,
        InlineRuntime,
    >,
    credentials: MemoryCredentials,
    rows: u64,
    reference: PgPool,
}

impl BootPage {
    const BEARER: &[u8] = b"Bearer john-laptop";
    const REQUEST: &str = r#"{"scopes": [{"scope": "tree/b_00000001", "cursor": null}]}"#;
    const SERVED_AT: u64 = 2_000_000;
    const REFERENCE_ROWS: i32 = 6_000;

    // Over the empty database `options` names, which it migrates and seeds with the tree.
    pub async fn new(options: PgConnectOptions, rows: u64) -> Result<Self, LatencyError> {
        let binding = ProbeBinding::new()?.into_binding();
        let registry = Arc::clone(binding.registry());
        let store = PgStore::new(options.clone(), PgPoolOptions::new(), Arc::clone(&registry));
        migrate(store.pool()).await?;
        MIGRATOR.run(store.pool()).await?;

        let john = AccountId::new("John Doe")?;
        let mut accounts = AccountTable::default();
        accounts.insert(Account::new(john.clone(), AccountName::new("John Doe")?));
        let mut tables = Tables::new(
            Epoch::new("Epoch one"),
            accounts,
            MemoryProbeTables::default(),
        );
        tables.apply(&Self::tree(&registry, &john, rows)?);
        InPostgres::fill(store.maintain().await?, &tables).await?;

        let wall = Arc::new(MemoryClock::new(EpochMs::ZERO));
        let Some(expires_at) = EpochMs::new(Self::SERVED_AT + 1) else {
            unreachable!("a time a millisecond on from one it serves at is a safe count");
        };
        let session = Session::new(SessionId::new("s_laptop"), john, expires_at);
        let credentials = MemoryCredentials::new(Arc::clone(&wall) as Arc<dyn Clock>)
            .with_session("john-laptop", session);
        let engine = Engine::new(
            store,
            binding,
            EngineClock::new(ServerClock::new(0, 0)?, Arc::clone(&wall) as Arc<dyn Clock>),
            Gates::new(Arc::new(RandomKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::new(MemoryPublisher::new()),
            InlineRuntime::new(),
        )?;

        let reference = PgPoolOptions::new().max_connections(1).connect_with(options).await?;
        sqlx::query("create table latency_reference (n integer primary key, body text)")
            .execute(&reference)
            .await?;
        sqlx::query("insert into latency_reference select n, repeat('t', 170) || n from generate_series(1, $1) n")
            .bind(Self::REFERENCE_ROWS)
            .execute(&reference)
            .await?;
        sqlx::query("vacuum analyze latency_reference").execute(&reference).await?;

        Ok(Self {
            engine,
            credentials,
            rows,
            reference,
        })
    }

    // John's scope holding his board, and the board's tree holding its tags, each tag in a seq of its own.
    pub fn tree(registry: &Registry, john: &AccountId, rows: u64) -> Result<Batch, LatencyError> {
        let decoded = |row: &str| -> Result<Row, LatencyError> {
            Ok(Row::decode(registry, &Json::parse(row.as_bytes())?)?)
        };
        let board = decoded(
            r#"{"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                "born": "1000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}"#,
        )?;
        let product = ScopeHead::product(john.clone(), ProductName::new("probe")?);
        let tree = ScopeHead::tree(
            TreeId::new("b_00000001")?,
            john.clone(),
            product.key().clone(),
            board.type_decl().id(),
        )?;

        let mut batch = Batch::new();
        let mut digest = Digest::ZERO;
        for n in 1..=rows {
            let tag = decoded(&format!(
                r#"{{"t": "tag", "id": "tag{n:06}", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                    "born": "1000:0:r_aaaaaaaaaaaa", "f": {{"label": ["Big task {n:06}", "1000:0:r_aaaaaaaaaaaa"]}},
                    "seq": {n}, "rc": 1000, "ru": 1000}}"#
            ))?;
            digest = tag.page_form().hash().map_or(digest, |hash| digest.add_hash(hash));
            batch.put_row(RowWrite::new(tree.key().clone(), &tag));
        }
        let Some(tree_seq) = Seq::new(rows) else {
            unreachable!("a tree of some tags holds fewer than a safe count");
        };
        batch.put_scope(tree.with_seq(tree_seq).with_digest(digest));

        let board_digest =
            board.page_form().hash().map_or(Digest::ZERO, |hash| Digest::ZERO.add_hash(hash));
        batch.put_row(RowWrite::new(product.key().clone(), &board));
        batch.put_scope(product.with_seq(Seq::FIRST).with_digest(board_digest));
        Ok(batch)
    }

    // Its connections ended, before its database goes.
    pub async fn close(self) {
        self.engine.store().pool().close().await;
        self.reference.close().await;
    }
}

impl Scenario for BootPage {
    const NAME: &str = "a boot page of 1 MiB from a tree of 10,000 rows, over PostgreSQL";
    const BUDGET: Duration = Duration::from_millis(20);
    #[cfg(target_os = "macos")]
    const PINS: Pins = Pins::new(Duration::from_micros(12_500), Duration::from_micros(1_200));
    #[cfg(not(target_os = "macos"))]
    const PINS: Pins = Pins::new(Duration::from_micros(9_200), Duration::from_micros(1_700));
    const RUNS: usize = 100;

    async fn time_once(&mut self) -> Result<Duration, LatencyError> {
        let version = self.engine.binding().registry().version().to_string();
        let headers = [("Authorization", Self::BEARER)];
        let received = Received::new(Some(&version), &headers, Self::REQUEST.as_bytes());
        let pull = Pull::new(
            self.engine.store(),
            &self.credentials,
            &self.engine,
            PullLimits::new(),
        );
        let Some(served_at) = EpochMs::new(Self::SERVED_AT) else {
            unreachable!("the time it serves at is a safe count");
        };

        let started = Instant::now();
        let answer = pull.run(&received, served_at).await?;
        let elapsed = started.elapsed();

        let answered = Json::parse(answer.body().as_str().as_bytes())?;
        let page = answered.get("pages").and_then(Json::as_array).and_then(|pages| pages.first());
        let total = page.and_then(|page| page.get("total")).and_then(Json::as_number);
        let total = total.and_then(|total| total.safe_count());
        if answer.status().get() != 200 || total != Some(self.rows) {
            return Err(LatencyError::Unexpected {
                scenario: Self::NAME,
                answer: answer.body().as_str().chars().take(200).collect(),
            });
        }
        Ok(elapsed)
    }

    // A page's worth of stored rows of a tag's length, read in their order from PostgreSQL by hand.
    async fn time_reference(&mut self) -> Result<Duration, LatencyError> {
        let started = Instant::now();

        let rows: Vec<String> =
            sqlx::query_scalar("select body from latency_reference where n > 0 order by n")
                .fetch_all(&self.reference)
                .await?;
        black_box(rows.iter().map(String::len).sum::<usize>());

        Ok(started.elapsed())
    }
}
