use std::sync::Arc;
use std::time::Duration;

use actions::errors::{NoLogTurn, ReadFailure, WriteFailure};
use actions::reads::{LogTurns, ReadAction, Reads, StoreReads};
use actions::share_log::ShareLogAction;
use actions::writes::Writes;
use binding::binding::{BoundGym, GymBinding, GymElsewhere, GymTables};
use binding::commands::dispatch::GymCommands;
use binding::declarations::Declarations;
use binding::door::held_account::DoorDesk;
use binding::door::write_action::{DoorAdmits, DoorAnswer, WriteAction};
use binding::projection::GymProjection;
use binding::rules::GymRules;
use product_gym::commands::share_log::ShareLog;
use product_gym::ids::AccountId;
use product_gym::share::LogShare;
use product_gym::time::EpochMillis;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use storage::frozen_workouts::PgFrozenWorkouts;
use storage::log_shares::PgLogShares;
use storage::receipts::PgReceipts;
use storage::schema::MIGRATOR;
use storage::sets::PgSets;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::postgres::InPostgres;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::clock::EpochMs;
use sync_core::json::Json;
use sync_memory::clock::MemoryEntropy;
use sync_memory::state::KeptSection;
use sync_postgres::store::PgStore;
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::inverse::NoInverses;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub type Engine<'c> = CorpusEngine<
    'c,
    InPostgres,
    GymRules,
    GymCommands<PgWorkouts, PgReceipts>,
    NoInverses,
    GymElsewhere,
    GymProjection<PgWorkouts, PgSets, PgReceipts, PgLogShares>,
    KeptSection,
>;

// The writes on a test engine of its own, as the service runs them on its threads.
pub struct EngineWrites<'c> {
    engine: Engine<'c>,
    desk: DoorDesk<PgWorkouts, PgSets, PgReceipts, PgWorkoutShares, PgLogShares>,
}

impl Writes for EngineWrites<'_> {
    async fn write<A: WriteAction + 'static>(
        &self,
        account: &AccountId,
        action: A,
    ) -> Result<DoorAnswer<A::Answer>, WriteFailure> {
        let account = Declarations::engine_account(account).map_err(WriteFailure::Account)?;
        let admits = DoorAdmits::new(&action, &self.desk, &account);
        let args = Json::parse(b"{}").unwrap();

        let called = self.engine.engine().call(&account, None, A::NAME, &args, &admits);
        let admitted = called.await.map_err(WriteFailure::Call)?;
        Ok(admits.answer(&admitted)?)
    }
}

// One turn, which a test may take itself: whoever finds it taken is told so at once.
pub struct OneTurn(Arc<Semaphore>);

impl LogTurns for OneTurn {
    type Turn = OwnedSemaphorePermit;

    async fn take(&self) -> Result<OwnedSemaphorePermit, NoLogTurn> {
        Arc::clone(&self.0).try_acquire_owned().map_err(|_| NoLogTurn::new(Duration::ZERO))
    }
}

type StoredGym<'c> = StoreReads<PgStore, PgWorkouts, PgSets, EngineWrites<'c>, OneTurn>;

// John's gym behind the two ports a door holds, on a clock the test sets.
pub struct Gym<'c> {
    writes: Arc<EngineWrites<'c>>,
    log_turns: Arc<OneTurn>,
    reads: StoredGym<'c>,
    account: AccountId,
}

impl<'c> Gym<'c> {
    pub fn tables() -> GymTables<PgWorkouts, PgSets, PgReceipts, PgLogShares> {
        GymTables::new(
            PgWorkouts::new(),
            PgSets::new(),
            PgReceipts::new(),
            PgLogShares::new(PgFrozenWorkouts::new()),
        )
    }

    pub async fn new(stores: &'c InPostgres, options: &PgConnectOptions, now: u64) -> Self {
        let binding = GymBinding::new().unwrap();
        let tables = Self::tables();
        let entropy = Arc::new(MemoryEntropy::new());
        let desk = binding.door_desk(&tables, PgWorkoutShares::new(), entropy).unwrap();
        let read_desk = binding.read_desk(&tables);

        let pool = PgPoolOptions::new().max_connections(1);
        let registry = Arc::clone(binding.registry());
        let store = Arc::new(PgStore::new(options.clone(), pool, registry));

        let bound: BoundGym<_, _, _, _> = binding.into_binding(tables).unwrap();
        let state = Json::parse(
            br#"{"epoch": "ep-1", "clock": {"ms": 1000, "counter": 0},
                 "accounts": {"john": {"name": "John Doe"}}, "scopes": {}, "rows": {}}"#,
        );
        let now = EpochMs::new(now).unwrap();
        let engine = CorpusEngine::new(stores, &state.unwrap(), bound, now).await.unwrap();

        let writes = Arc::new(EngineWrites { engine, desk });
        let log_turns = Arc::new(OneTurn(Arc::new(Semaphore::new(1))));
        let reads = StoreReads::new(
            store,
            read_desk,
            Arc::clone(&writes),
            Arc::clone(&log_turns),
        );
        Self {
            reads,
            writes,
            log_turns,
            account: AccountId::new("john"),
        }
    }

    pub fn set_clock(&self, now: EpochMillis) {
        self.writes.engine.wall().set(EpochMs::new(now.millis()).unwrap());
    }

    // What a write gym lets through answers.
    pub async fn write<A: WriteAction + 'static>(&self, action: A) -> A::Answer {
        match self.writes.write(&self.account, action).await.unwrap() {
            DoorAnswer::Done(answer) => answer,
            DoorAnswer::Refused(refusal) => panic!("{} is refused: {refusal}", A::NAME),
            DoorAnswer::Stopped { code } => panic!("the engine stops {}: {code}", A::NAME),
        }
    }

    // The words a write is refused in.
    pub async fn refused<A: WriteAction + 'static>(&self, action: A) -> String {
        match self.writes.write(&self.account, action).await.unwrap() {
            DoorAnswer::Done(_) => panic!("{} is let through", A::NAME),
            DoorAnswer::Refused(refusal) => refusal.to_string(),
            DoorAnswer::Stopped { code } => panic!("the engine stops {}: {code}", A::NAME),
        }
    }

    // What a write that failed inside tells the log.
    pub async fn failed<A: WriteAction + 'static>(&self, action: A) -> String {
        match self.writes.write(&self.account, action).await {
            Ok(_) => panic!("{} is answered", A::NAME),
            Err(failure) => failure.to_string(),
        }
    }

    pub async fn read<A: ReadAction>(&self, action: &A) -> A::Answer {
        self.reads.read(&self.account, action).await.unwrap()
    }

    pub async fn unread<A: ReadAction>(&self, action: &A) -> ReadFailure
    where
        A::Answer: std::fmt::Debug,
    {
        self.reads.read(&self.account, action).await.unwrap_err()
    }

    pub async fn take_log_turn(&self) -> OwnedSemaphorePermit {
        self.log_turns.take().await.unwrap()
    }

    pub async fn share_log(&self, asked: ShareLog) -> Result<LogShare, WriteFailure> {
        let sharing = ShareLogAction::new(Arc::clone(&self.writes), Arc::clone(&self.log_turns));
        match sharing.run(&self.account, asked).await? {
            DoorAnswer::Done(share) => Ok(share),
            DoorAnswer::Refused(refusal) => panic!("the link is refused: {refusal}"),
            DoorAnswer::Stopped { code } => panic!("the engine stops the link: {code}"),
        }
    }

    // An intent of John's own device, which nothing refuses.
    pub async fn admit(&self, intent: &str) {
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let args = Json::parse(b"{}").unwrap();
        let account = Declarations::engine_account(&self.account).unwrap();
        let admits = InOrder::new(FixedIntent::new(&intent));

        let engine = self.writes.engine.engine();
        let admitted = engine.call(&account, None, "device", &args, &admits).await.unwrap();
        assert!(!admitted.is_refused(), "{admitted:?}");
    }
}

// A database of the test's own with both schemas migrated, dropped after the test whether it passes or not.
pub async fn with_postgres<T>(
    test_name: &str,
    test: impl AsyncFnOnce(&InPostgres, &PgConnectOptions) -> T,
) -> T {
    let name = format!("gyms_actions_{test_name}");
    let database = ScratchDatabase::new("GYM_TEST_DATABASE_URL", &name).await.unwrap();

    database
        .lend(async |options| {
            let registry = Arc::clone(GymBinding::new().unwrap().registry());
            let stores = InPostgres::new(options, registry).await.unwrap();
            let pool = PgPoolOptions::new()
                .max_connections(1)
                .connect_with(options.clone())
                .await
                .unwrap();
            MIGRATOR.run(&pool).await.unwrap();
            pool.close().await;

            let tested = test(&stores, options).await;

            stores.close().await;
            tested
        })
        .await
        .unwrap()
}
