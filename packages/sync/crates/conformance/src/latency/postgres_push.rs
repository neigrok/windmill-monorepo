use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::{AccountId, AccountName};
use sync_core::json::Json;
use sync_core::seq::NameOrder;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::credentials::MemoryCredentials;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_memory::tables::{AccountTable, Tables};
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::postgres::MIGRATOR;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::actions::push::{Push, PushLimits};
use sync_server::admission::gates::{Gates, RandomKeyHash};
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::envelope::Received;
use sync_server::ports::clock::Clock;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::NothingElsewhere;
use sync_server::ports::store::{Account, Epoch, Store};
use sync_server::runtimes::InlineRuntime;

use crate::errors::LatencyError;
use crate::latency::phone::Phone;
use crate::latency::scenario::Scenario;
use crate::postgres::InPostgres;
use crate::scratch_database::ScratchDatabase;

// John Doe's phone pushing one intent at a time over PostgreSQL, each push acknowledging the result before it.
pub struct PostgresPush {
    engine: Engine<
        PgStore,
        ProbeRules,
        ProbeCommands,
        ProbeInverses,
        NothingElsewhere,
        ProbeProjection,
        InlineRuntime,
    >,
    wall: Arc<MemoryClock>,
    credentials: MemoryCredentials,
    session_replicas: MemorySessionReplicas,
    phone: Phone,
    database: ScratchDatabase,
}

impl PostgresPush {
    const BEARER: &[u8] = b"Bearer john-phone";

    // Over a scratch database of its own, migrated and seeded with John Doe's account, or dropped again if that fails.
    pub async fn new() -> Result<Self, LatencyError> {
        let binding = ProbeBinding::new()?.into_binding();
        let registry = Arc::clone(binding.registry());
        let john = AccountId::new("John Doe")?;
        let mut accounts = AccountTable::default();
        accounts.insert(Account::new(
            john.clone(),
            AccountName::new("John Doe")?,
            NameOrder::ZERO,
        ));
        let epoch = Epoch::new("Epoch one")?;
        let tables = Tables::new(epoch.clone(), accounts, MemoryProbeTables::default());

        let wall = Arc::new(MemoryClock::new(EpochMs::ZERO));
        let Some(expires_at) = EpochMs::new(9_000_000_000) else {
            unreachable!("an expiry past every push is a safe count");
        };
        let session = Session::new(SessionId::new("s_john"), john, expires_at);
        let credentials = MemoryCredentials::new(Arc::clone(&wall) as Arc<dyn Clock>)
            .with_session("john-phone", session);

        let name = format!("sync_pg_test_latency_{}", Self::KEY);
        let database = ScratchDatabase::new(ScratchDatabase::VARIABLE, &name).await?;
        let built = async {
            let store = PgStore::new(database.options(), PgPoolOptions::new(), registry);
            migrate(store.pool()).await?;
            MIGRATOR.run(store.pool()).await?;
            InPostgres::fill(store.maintain().await?, &tables).await?;

            let engine = Engine::new(
                ServedStore::new(store, epoch),
                binding,
                EngineClock::new(ServerClock::new(0, 0)?, Arc::clone(&wall) as Arc<dyn Clock>),
                Gates::new(Arc::new(RandomKeyHash::new())),
                Arc::new(MemoryEntropy::new()),
                Arc::new(MemoryPublisher::new()),
                InlineRuntime::new(),
            )?;
            Ok::<_, LatencyError>(engine)
        };

        match built.await {
            Ok(engine) => Ok(Self {
                engine,
                wall,
                credentials,
                session_replicas: MemorySessionReplicas::new(),
                phone: Phone::new(),
                database,
            }),
            Err(failure) => Err(database.drop_after(failure).await),
        }
    }
}

impl Scenario for PostgresPush {
    const KEY: &str = "push";
    const NAME: &str = "a push of one intent of 16 deltas, over PostgreSQL";
    const BUDGET: Duration = Duration::from_millis(10);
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
        let applied: Vec<Option<&str>> =
            results.iter().map(|result| result.get("s").and_then(Json::as_str)).collect();
        if answer.status().get() != 200 || applied != [Some("ok")] {
            return Err(LatencyError::Unexpected {
                scenario: Self::NAME,
                answer: answer.body().as_str().to_string(),
            });
        }
        Ok(elapsed)
    }

    // Its connections end before its database is dropped.
    async fn close(self) -> Result<(), LatencyError> {
        self.engine.store().pool().close().await;
        self.database.drop().await?;
        Ok(())
    }
}
