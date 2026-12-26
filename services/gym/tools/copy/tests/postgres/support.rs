use std::collections::BTreeSet;
use std::sync::Arc;

use actions::read_shared_log::ReadSharedLogAction;
use actions::read_shared_workout::ReadSharedWorkoutAction;
use binding::binding::{GymBinding, GymTables};
use copy::copy::CopyGym;
use copy::report::CopyReport;
use copy::source::SourceDatabase;
use product_gym::reads::history::{HistoryFilter, HistoryWorkout};
use product_gym::reads::shared_workout::SharedWorkout;
use product_gym::share::ShareToken;
use product_gym::time::Period;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, Executor, PgConnection};
use storage::frozen_workouts::PgFrozenWorkouts;
use storage::log_shares::PgLogShares;
use storage::sets::PgSets;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;
use sync_postgres::store::PgStore;
use sync_server::ports::clock::Clock;

// The C++ server's database as the fixture holds it, and a new target.
pub struct CopyDatabases {
    source: PgConnectOptions,
    target: PgConnectOptions,
}

impl CopyDatabases {
    // What `tools/products-copy/old_server/pull.py` answered beside the fixture's rows.
    pub fn pulls(&self) -> &'static str {
        include_str!("../../fixture/pulls.jsonl")
    }

    // The copy as the tool runs it.
    pub fn copy(&self) -> CopyGym {
        CopyGym::new(self.source.clone(), self.target.clone(), self.day_after()).unwrap()
    }

    // The day after the fixture was made.
    pub fn day_after(&self) -> EpochMs {
        EpochMs::new(1_798_133_400_000).unwrap()
    }

    pub fn source(&self) -> SourceDatabase {
        SourceDatabase::new(self.source.clone())
    }

    pub async fn change_source(&self, sql: &'static str) {
        let mut source = PgConnection::connect_with(&self.source).await.unwrap();
        source.execute(sql).await.unwrap();
        source.close().await.unwrap();
    }

    // What a query of the target answers, a row a line.
    pub async fn target_lines(&self, sql: &'static str) -> Vec<String> {
        let mut target = PgConnection::connect_with(&self.target).await.unwrap();
        let lines = sqlx::query_scalar(sql).fetch_all(&mut target).await.unwrap();
        target.close().await.unwrap();
        lines
    }

    // What the service answers whoever has a link the source gave, workout by workout.
    pub async fn opened_links(&self) -> Vec<String> {
        let binding = GymBinding::new().unwrap();
        let tables = GymTables::new(PgWorkouts::new(), PgSets::new(), (), ());
        let clock: Arc<dyn Clock> = Arc::new(MemoryClock::new(self.day_after()));
        let store = Arc::new(PgStore::new(
            self.target.clone(),
            PgPoolOptions::new().max_connections(1),
            Arc::clone(binding.registry()),
        ));
        let shared_workout = ReadSharedWorkoutAction::new(
            Arc::clone(&store),
            binding.read_desk(&tables),
            PgWorkoutShares::new(),
            Arc::clone(&clock),
        );
        let shared_log = ReadSharedLogAction::new(
            Arc::clone(&store),
            binding.read_desk(&tables),
            PgLogShares::new(PgFrozenWorkouts::new()),
            clock,
        );

        let mut source = PgConnection::connect_with(&self.source).await.unwrap();
        let sent: Vec<(String, String, bool)> = sqlx::query_as(
            "select session_id, token, false from gym_session_shares
             union all select id, token, true from gym_log_shares order by 3, 1",
        )
        .fetch_all(&mut source)
        .await
        .unwrap();
        source.close().await.unwrap();

        let mut opened = Vec::new();
        for (id, token, is_log) in sent {
            let token = ShareToken::sent(&token).unwrap();
            let lines: Option<Vec<String>> = match is_log {
                true => {
                    let whole = HistoryFilter::new(Period::WHOLE);
                    let shared = shared_log.run(&token, whole).await.unwrap();
                    shared.map(|log| log.history().workouts().iter().map(Self::logged).collect())
                }
                false => {
                    let shared = shared_workout.run(&token).await.unwrap();
                    shared.map(|workout| vec![Self::shared(&workout)])
                }
            };

            match lines {
                Some(lines) => {
                    opened.extend(lines.iter().map(|line| format!("{id} opens {line}")));
                }
                None => opened.push(format!("{id} opens nothing")),
            }
        }
        store.pool().close().await;
        opened
    }

    // A workout of a shared log: its name, its movements' and what it moved.
    pub fn logged(workout: &HistoryWorkout) -> String {
        let named = workout.workout().shown_name().unwrap_or("no routine");
        let names: BTreeSet<&str> = workout.movements().map(|movement| movement.name()).collect();
        let names: Vec<&str> = names.into_iter().collect();
        let moved = workout.totals(None).tonnage_kg().unwrap();

        format!("{named} [{}] {moved} kg", names.join(", "))
    }

    // A workout shared alone: its name, its movements' and how many of its sets have a note.
    pub fn shared(shared: &SharedWorkout) -> String {
        let named = shared.workout().shown_name().unwrap_or("no routine");
        let sets = shared.sets();
        let names: BTreeSet<&str> =
            sets.iter().filter_map(|noted| shared.movement_name(noted.set().movement())).collect();
        let names: Vec<&str> = names.into_iter().collect();
        let noted = sets.iter().filter(|noted| !noted.note().is_empty()).count();

        format!(
            "{named} [{}] {} sets, {noted} with a note",
            names.join(", "),
            sets.len()
        )
    }

    // How many rows the target's tables hold of what a copy writes.
    pub async fn held(&self) -> String {
        let counts = "select concat_ws(', ',
             (select count(*) from sync.accounts) || ' accounts', (select count(*) from sync.scopes) || ' scopes',
             (select count(*) from sync.rows) || ' rows', (select count(*) from gym.sessions) || ' sessions',
             (select count(*) from gym.sets) || ' sets', (select count(*) from gym.session_shares) || ' workout links',
             (select count(*) from gym.log_shares) || ' log links',
             (select count(*) from gym.log_share_sessions) || ' frozen')";
        self.target_lines(counts).await.remove(0)
    }

    // The words a copy of these pulls stops with, once the target is seen to hold nothing; it is made new again after.
    pub async fn refusal(&self, pulls: &str) -> String {
        let copied = self.copy().run(pulls.as_bytes(), &mut CopyReport::new()).await;
        let refusal = copied.unwrap_err().to_string();

        assert_eq!(
            self.held().await,
            "0 accounts, 0 scopes, 0 rows, 0 sessions, 0 sets, 0 workout links, 0 log links, 0 frozen"
        );
        let mut target = PgConnection::connect_with(&self.target).await.unwrap();
        target.execute("drop schema sync, gym cascade").await.unwrap();
        target.close().await.unwrap();
        refusal
    }
}

// Both databases created for one test, dropped after it whether it passes or not.
pub async fn with_databases<T>(test_name: &str, test: impl AsyncFnOnce(&CopyDatabases) -> T) -> T {
    let variable = "GYM_TEST_DATABASE_URL";
    let source_name = format!("gym_pg_test_copy_{test_name}_source");
    let target_name = format!("gym_pg_test_copy_{test_name}_target");
    let source_database = ScratchDatabase::new(variable, &source_name).await.unwrap();
    let target_database = ScratchDatabase::new(variable, &target_name).await.unwrap();

    let lent = source_database.lend(async |source| {
        let lent = target_database.lend(async |target| {
            let databases = CopyDatabases {
                source: source.clone(),
                target: target.clone(),
            };

            let schema = include_str!("../../../../../../backend/db/schema.sql");
            let old_tables = include_str!("../../../../../../backend/db/old_products.sql");
            let rows = include_str!("../../fixture/source.sql");
            for sql in [schema, old_tables, rows] {
                databases.change_source(sql).await;
            }

            test(&databases).await
        });
        lent.await.unwrap()
    });
    lent.await.unwrap()
}
