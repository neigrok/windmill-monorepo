use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::{AccountId, AccountName};
use sync_core::json::Json;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::credentials::MemoryCredentials;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::session_replicas::MemorySessionReplicas;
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
use sync_server::actions::push::{Push, PushLimits};
use sync_server::admission::gates::{Gates, RandomKeyHash};
use sync_server::engine::{Engine, EngineClock};
use sync_server::envelope::Received;
use sync_server::ports::clock::Clock;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::store::{Account, Epoch, Store};
use sync_server::runtimes::InlineRuntime;

use crate::errors::LatencyError;
use crate::latency::phone::Phone;
use crate::latency::scenario::{Pins, Scenario};
use crate::postgres::InPostgres;

// John Doe's phone pushing its intents one at a time to the probe's engine over PostgreSQL, each push
// acknowledging every result before its own.
pub struct PostgresPush {
    engine: Engine<
        PgStore,
        ProbeRules,
        ProbeCommands,
        ProbeInverses,
        ProbeElsewhere,
        ProbeProjection,
        InlineRuntime,
    >,
    wall: Arc<MemoryClock>,
    credentials: MemoryCredentials,
    session_replicas: MemorySessionReplicas,
    phone: Phone,
    reference: PgPool,
    references: i64,
}

impl PostgresPush {
    const BEARER: &[u8] = b"Bearer john-phone";
    const REFERENCE_WRITES: usize = 16;

    // Over the empty database `options` names, which it migrates and seeds with John Doe's account.
    pub async fn new(options: PgConnectOptions) -> Result<Self, LatencyError> {
        let binding = ProbeBinding::new()?.into_binding();
        let registry = Arc::clone(binding.registry());
        let store = PgStore::new(options.clone(), PgPoolOptions::new(), registry);
        migrate(store.pool()).await?;
        MIGRATOR.run(store.pool()).await?;

        let john = AccountId::new("John Doe")?;
        let mut accounts = AccountTable::default();
        accounts.insert(Account::new(john.clone(), AccountName::new("John Doe")?));
        let tables = Tables::new(
            Epoch::new("Epoch one"),
            accounts,
            MemoryProbeTables::default(),
        );
        InPostgres::fill(store.maintain().await?, &tables).await?;

        let wall = Arc::new(MemoryClock::new(EpochMs::ZERO));
        let Some(expires_at) = EpochMs::new(9_000_000_000) else {
            unreachable!("an expiry past every push is a safe count");
        };
        let session = Session::new(SessionId::new("s_john"), john, expires_at);
        let credentials = MemoryCredentials::new(Arc::clone(&wall) as Arc<dyn Clock>)
            .with_session("john-phone", session);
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
        sqlx::query(
            "create table latency_reference (n bigint primary key, scope bigint, seq bigint, body text)",
        )
        .execute(&reference)
        .await?;
        sqlx::query("create index latency_reference_seq on latency_reference (scope, seq)")
            .execute(&reference)
            .await?;

        Ok(Self {
            engine,
            wall,
            credentials,
            session_replicas: MemorySessionReplicas::new(),
            phone: Phone::new(),
            reference,
            references: 0,
        })
    }

    // Its connections ended, before its database goes.
    pub async fn close(self) {
        self.engine.store().pool().close().await;
        self.reference.close().await;
    }
}

impl Scenario for PostgresPush {
    const NAME: &str = "a push of one intent of 16 deltas, over PostgreSQL";
    const BUDGET: Duration = Duration::from_millis(10);
    #[cfg(target_os = "macos")]
    const PINS: Pins = Pins::new(Duration::from_micros(1_500), Duration::from_micros(330));
    #[cfg(not(target_os = "macos"))]
    const PINS: Pins = Pins::new(Duration::from_micros(1_600), Duration::from_micros(490));
    const RUNS: usize = 300;

    async fn time_once(&mut self) -> Result<Duration, LatencyError> {
        self.phone.send();
        let server_now = self.phone.sent_at();
        let body = self.phone.push();
        let version = self.engine.binding().registry().version().to_string();
        let headers = [("Authorization", Self::BEARER)];
        let received = Received::new(Some(&version), &headers, body.as_bytes());
        let push = Push::new(
            &self.engine,
            &self.credentials,
            &self.session_replicas,
            PushLimits::new(),
        );
        self.wall.set(server_now);

        let started = Instant::now();
        let answer = push.run(&received, server_now).await?;
        let elapsed = started.elapsed();

        let answered = Json::parse(answer.body().as_str().as_bytes())?;
        let results = answered.get("results").and_then(Json::as_array).unwrap_or_default();
        let applied = results.iter().map(|result| result.get("s").and_then(Json::as_str));
        let applied: Vec<Option<&str>> = applied.collect();
        if answer.status().get() != 200 || applied != [Some("ok")] {
            return Err(LatencyError::Unexpected {
                scenario: Self::NAME,
                answer: answer.body().as_str().to_string(),
            });
        }
        Ok(elapsed)
    }

    // A transaction of as many statements as the push sends, each writing a row of a delta's length into an
    // indexed table, and its commit, by hand.
    async fn time_reference(&mut self) -> Result<Duration, LatencyError> {
        let started = Instant::now();

        let mut transaction = self.reference.begin().await?;
        for _ in 0..Self::REFERENCE_WRITES {
            self.references += 1;
            sqlx::query("insert into latency_reference values ($1, 1, $1, repeat('d', 160))")
                .bind(self.references)
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;

        Ok(started.elapsed())
    }
}
