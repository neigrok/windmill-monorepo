use std::sync::Arc;
use std::time::Duration;

use actions::answer_echoes::AnswerEchoes;
use actions::derive_echoes::{DeriveEchoes, Passed};
use actions::errors::CommitFailure;
use actions::signal_echoes::SignalEchoes;
use actions::transactions::commit_batch;
use binding::binding::JournalBinding;
use binding::projection::JournalProjection;
use binding::rules::JournalRules;
use echoes::batch::EchoBatch;
use echoes::echo_account::EchoesAnswer;
use echoes::ids::AccountId;
use echoes::signals::Reaction;
use models::echo_models::EchoModels;
use pages::clock::EpochMillis;
use pages::day::Day;
use sqlx::postgres::PgPoolOptions;
use sqlx::{AssertSqlSafe, PgPool};
use storage::echo_tables::PgEchoTables;
use storage::schema::MIGRATOR;
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::postgres::InPostgres;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId as EngineAccount, ReplicaId};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::state::KeptSection;
use sync_postgres::store::PgStore;
use sync_server::ports::clock::Clock;
use sync_server::ports::inverse::NoInverses;
use sync_server::ports::product::{NoCommands, NothingElsewhere, Origin};
use sync_server::ports::store::{ReadTransaction, Store};
use tokio::time::timeout;

use crate::played_services::PlayedServices;

pub type Worker = DeriveEchoes<PgStore, PgEchoTables, EchoModels>;

// The journals of Jane, John and Mary on a database of the test's own, with Echoes at work beside them.
pub struct Journals<'c> {
    engine: CorpusEngine<
        'c,
        InPostgres,
        JournalRules,
        NoCommands,
        NoInverses,
        NothingElsewhere,
        JournalProjection<PgEchoTables>,
        KeptSection,
    >,
    pool: PgPool,
    store: Arc<PgStore>,
    clock: Arc<MemoryClock>,
    models: Arc<EchoModels>,
    pub services: Arc<PlayedServices>,
    pub worker: Arc<Worker>,
    saves: u64,
    now: u64,
}

impl<'c> Journals<'c> {
    // The first moment of 2026-10-01.
    pub const START: u64 = 1_790_812_800_000;

    // Dropped after the test whether it passes or not. No test outlasts the minute.
    pub async fn with(test_name: &str, test: impl AsyncFnOnce(&mut Journals<'_>)) {
        let name = format!("journals_work_{test_name}");
        let database = ScratchDatabase::new("JOURNAL_TEST_DATABASE_URL", &name).await.unwrap();

        let tested = database.lend(async |options| {
            let registry = Arc::clone(JournalBinding::new().unwrap().registry());
            let stores = InPostgres::new(options, Arc::clone(&registry)).await.unwrap();
            let connections = || PgPoolOptions::new().max_connections(4);
            let pool = connections().connect_with(options.clone()).await.unwrap();
            MIGRATOR.run(&pool).await.unwrap();

            let store = PgStore::new(options.clone(), connections(), registry);
            let mut journals = Journals::new(&stores, pool, store).await;
            let tested = timeout(Duration::from_secs(60), test(&mut journals)).await;

            journals.pool.close().await;
            drop(journals);
            stores.close().await;
            tested
        });
        tested.await.unwrap().unwrap();
    }

    async fn new(stores: &'c InPostgres, pool: PgPool, store: PgStore) -> Self {
        let state = br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {
            "Jane": {"name": "Jane Doe"}, "John": {"name": "John Doe"}, "Mary": {"name": "Mary Major"}}}"#;
        let state = Json::parse(state).unwrap();
        let start = EpochMs::new(Self::START).unwrap();
        let binding = JournalBinding::new().unwrap().into_binding(PgEchoTables::new()).unwrap();
        let engine = CorpusEngine::new(stores, &state, binding, start).await.unwrap();

        let (services, address) = PlayedServices::serve().await;
        let url = || address.parse().unwrap();
        let models = Arc::new(EchoModels::new(url(), "platform secret", url(), url()).unwrap());
        let store = Arc::new(store);
        let clock = Arc::new(MemoryClock::new(start));

        Self {
            worker: Self::start_worker(&store, &models, &clock),
            engine,
            pool,
            store,
            clock,
            models,
            services,
            saves: 0,
            now: Self::START,
        }
    }

    fn start_worker(
        store: &Arc<PgStore>,
        models: &Arc<EchoModels>,
        clock: &Arc<MemoryClock>,
    ) -> Arc<Worker> {
        Arc::new(DeriveEchoes::new(
            Arc::clone(store),
            Arc::new(JournalBinding::new().unwrap().stored_pages()),
            PgEchoTables::new(),
            Arc::clone(models),
            Arc::clone(clock) as Arc<dyn Clock>,
            Arc::new(MemoryEntropy::new()),
        ))
    }

    // The process ends and another starts, which knows of the first what its tables hold.
    pub fn restart(&mut self) {
        self.worker = Self::start_worker(&self.store, &self.models, &self.clock);
    }

    pub fn wait_seconds(&mut self, seconds: u64) {
        self.now += seconds * 1_000;
        let now = EpochMs::new(self.now).unwrap();
        self.clock.set(now);
        self.engine.wall().set(now);
    }

    // What a device of its own changed since it saw the text that stood. A delete is a save of no words.
    pub async fn save(&mut self, account: &str, edits: &[(&str, &str, &str)]) {
        self.saves += 1;
        let origin = Origin::Replica {
            replica: ReplicaId::new(&format!("rp_{:032x}", self.saves)).unwrap(),
            n: IntentNumber::FIRST,
        };
        let deltas = edits.iter().map(|(day, stood, words)| {
            format!(
                r#"{{"t": "page", "id": "{day}", "x": {{"body": {{"text": "{words}", "base": {{"text": "{stood}"}}}}}}}}"#
            )
        });
        let deltas: Vec<String> = deltas.collect();
        let intent = format!(
            r#"{{"scope": "self/journal", "d": [{}]}}"#,
            deltas.join(", ")
        );
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let account = EngineAccount::new(account).unwrap();

        let admitted = SentIntent::new(&account, &origin, &intent).admit(self.engine.engine());
        admitted.await.unwrap();
    }

    // A new page, once its quiet is over and the worker has nothing left to do.
    pub async fn write_page(&mut self, account: &str, day: &str, words: &str) {
        self.save(account, &[(day, "", words)]).await;
        self.wait_seconds(8);
        self.work().await;
    }

    // A batch stored as every action stores its own.
    pub async fn store(&self, account: &str, batch: &EchoBatch) -> Result<(), CommitFailure> {
        let epoch = self.store.read().await.unwrap().find_epoch().await.unwrap();
        let write = self.store.write(&EngineAccount::new(account).unwrap(), &epoch).await;
        commit_batch(&PgEchoTables::new(), write, batch).await
    }

    pub async fn erase(&self, account: &str) {
        self.engine.engine().erase_account(&EngineAccount::new(account).unwrap()).await.unwrap();
    }

    // The person's answer, told now.
    pub async fn answer(&self, account: &str, is_on: bool) {
        let answer = EchoesAnswer::new(is_on, EpochMillis::new(self.now));
        let action = AnswerEchoes::new(Arc::clone(&self.store), PgEchoTables::new());
        action.run(&AccountId::new(account), answer).await.unwrap();
    }

    pub async fn react(&self, account: &str, day: &str, match_day: Option<&str>, to: Reaction) {
        let day = Day::new(day).unwrap();
        let match_day = match_day.map(|day| Day::new(day).unwrap());
        let action = SignalEchoes::new(Arc::clone(&self.store), PgEchoTables::new());
        action.run(&AccountId::new(account), day, match_day, to).await.unwrap();
    }

    // Passes until one has nothing to do, each told as it ended.
    pub async fn work(&self) -> Vec<Passed> {
        let mut passes = Vec::new();
        loop {
            let passed = self.worker.run().await.unwrap();
            match passed {
                Passed::Derived { .. } | Passed::Reopened { .. } => passes.push(passed),
                Passed::Idle | Passed::Paused { .. } | Passed::NoEmbedder => return passes,
            }
        }
    }

    // One pass, and what happens while its call of this step is on its way.
    pub async fn work_while(
        &mut self,
        step: &'static str,
        meanwhile: impl AsyncFnOnce(&mut Self),
    ) -> Passed {
        let worker = Arc::clone(&self.worker);
        let services = Arc::clone(&self.services);
        services.hold(step);

        let (passed, ()) = tokio::join!(worker.run(), async {
            services.reached().await;
            meanwhile(self).await;
            services.let_go();
        });
        passed.unwrap()
    }

    // The tables of the whole database that hold one of the words, as text or as its bytes.
    pub async fn tables_holding(&self, words: &[&str]) -> Vec<String> {
        let tables: Vec<String> = sqlx::query_scalar(
            "select format('%I.%I', nspname, relname) from pg_class
             join pg_namespace on pg_namespace.oid = relnamespace
             where relkind in ('r', 'p') and nspname not in ('pg_catalog', 'information_schema')
             order by 1",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap();

        let mut holding = Vec::new();
        for table in tables {
            let found: bool = sqlx::query_scalar(AssertSqlSafe(format!(
                "select exists (
                   select from {table} as held, unnest($1::text[]) as word
                   where held::text like '%' || word || '%'
                     or held::text like '%' || encode(convert_to(word, 'UTF8'), 'hex') || '%')"
            )))
            .bind(words)
            .fetch_one(&self.pool)
            .await
            .unwrap();

            if found {
                holding.push(table);
            }
        }
        holding
    }

    // Each echo by its account, its page's day and passage, and the day and passage it points at.
    pub async fn echoes(&self) -> Vec<String> {
        self.told(
            "select concat_ws(' ', echo.account, own.day, convert_from(own.words, 'UTF8'), '->',
               matched.day, convert_from(matched.words, 'UTF8'))
             from journal.echoes echo
             join journal.spans own on own.id = trigger_span
             join journal.spans matched on matched.id = match_span order by 1",
        )
        .await
    }

    // Each page by its account and day, and what is owed for it.
    pub async fn pages(&self) -> Vec<String> {
        self.told(
            "select concat_ws(' ', account, day, state, cause) from journal.echo_pages order by account, day",
        )
        .await
    }

    // Each account, whether its Echoes is on, and what it has spent.
    pub async fn accounts(&self) -> Vec<String> {
        self.told(
            "select concat_ws(' ', account, case when is_on then 'on' else 'off' end,
               cardinality(judged_at), 'judged', cuts, 'cut') from journal.echo_accounts order by account",
        )
        .await
    }

    async fn told(&self, statement: &'static str) -> Vec<String> {
        sqlx::query_scalar(statement).fetch_all(&self.pool).await.unwrap()
    }
}
