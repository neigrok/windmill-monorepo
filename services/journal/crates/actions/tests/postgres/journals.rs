use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use actions::answer_echoes::AnswerEchoes;
use actions::calls::SignedCalls;
use actions::compare_page::ComparePage;
use actions::cut_page::CutPage;
use actions::derive_echoes::{DerivationEnd, DeriveEchoes, Passed};
use actions::errors::{ActionFailure, CommitFailure};
use actions::explain_page::{ExplainPage, ExplainedPage};
use actions::judge_page::JudgePage;
use actions::list_echoes::ListEchoes;
use actions::measure_owed_work::MeasureOwedWork;
use actions::signal_echoes::SignalEchoes;
use actions::transactions::commit_batch;
use binding::binding::JournalBinding;
use binding::projection::JournalProjection;
use binding::rules::JournalRules;
use echoes::batch::EchoBatch;
use echoes::echo_account::EchoesAnswer;
use echoes::ids::AccountId;
use echoes::owed_work::OwedWork;
use echoes::signals::Reaction;
use models::ai_service::AiServiceClient;
use models::embedder::EmbedderClient;
use models::platform::PlatformClient;
use product_journal::clock::EpochMillis;
use product_journal::day::Day;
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
use tokio::sync::Mutex;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::played_services::PlayedServices;

pub type Worker =
    DeriveEchoes<PgStore, PgEchoTables, PlatformClient, AiServiceClient, EmbedderClient>;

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
    pub services: Arc<PlayedServices>,
    // Where all three services are played.
    address: String,
    pub worker: Arc<Mutex<Worker>>,
    // Told to stop as the service is, which begins no step then.
    pub stop: CancellationToken,
    saves: AtomicU64,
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
        let store = Arc::new(store);
        let clock = Arc::new(MemoryClock::new(start));

        Self {
            worker: Self::start_worker(&store, &address, &clock),
            stop: CancellationToken::new(),
            engine,
            pool,
            store,
            clock,
            services,
            address,
            saves: AtomicU64::new(0),
            now: Self::START,
        }
    }

    fn start_worker(
        store: &Arc<PgStore>,
        address: &str,
        clock: &Arc<MemoryClock>,
    ) -> Arc<Mutex<Worker>> {
        let tables = PgEchoTables::new();
        let clock = Arc::clone(clock) as Arc<dyn Clock>;

        let address = || address.parse().unwrap();
        let platform = PlatformClient::new(address(), "platform secret").unwrap();
        let ai_service = AiServiceClient::new(address()).unwrap();
        let embedder = Arc::new(EmbedderClient::new(address()).unwrap());
        let entropy = Arc::new(MemoryEntropy::new());
        let calls = SignedCalls::new(Arc::new(platform), Arc::new(ai_service), entropy);
        let calls = Arc::new(calls);

        let cut = CutPage::new(
            Arc::clone(store),
            Arc::new(JournalBinding::new().unwrap().stored_pages()),
            tables,
            Arc::clone(&calls),
            Arc::clone(&embedder),
            Arc::clone(&clock),
        );
        let compare = Arc::new(ComparePage::new(Arc::clone(store), tables));
        let judge = JudgePage::new(
            Arc::clone(store),
            tables,
            compare,
            calls,
            Arc::clone(&clock),
        );
        let worker = DeriveEchoes::new(Arc::clone(store), tables, cut, judge, embedder, clock);
        Arc::new(Mutex::new(worker))
    }

    // The process ends and another starts, which knows of the first what its tables hold.
    pub fn restart(&mut self) {
        self.worker = Self::start_worker(&self.store, &self.address, &self.clock);
        self.stop = CancellationToken::new();
    }

    pub fn wait_seconds(&mut self, seconds: u64) {
        self.now += seconds * 1_000;
        let now = EpochMs::new(self.now).unwrap();
        self.clock.set(now);
        self.engine.wall().set(now);
    }

    // What a device of its own changed since it saw the text that stood. A delete is a save of no words.
    pub async fn save(&self, account: &str, edits: &[(&str, &str, &str)]) {
        let device = self.saves.fetch_add(1, Ordering::Relaxed);
        let origin = Origin::Replica {
            replica: ReplicaId::new(&format!("rp_{device:032x}")).unwrap(),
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

    // The person's answer, told now. The platform owes it until it is kept, so one that lost to the worker is told again.
    pub async fn answer(&self, account: &str, is_on: bool) {
        let account = AccountId::new(account);
        let answer = EchoesAnswer::new(is_on, EpochMillis::new(self.now));
        let action = AnswerEchoes::new(Arc::clone(&self.store), PgEchoTables::new());

        loop {
            match action.run(&account, answer).await {
                Err(ActionFailure::Contended { .. }) => {}
                told => return told.unwrap(),
            }
        }
    }

    // The whole journal's echoes as their reader is shown them, and how many of its pages hold writing.
    pub async fn listed(&self, account: &str) -> (Vec<String>, usize) {
        let stored_pages = Arc::new(JournalBinding::new().unwrap().stored_pages());
        let action = ListEchoes::new(Arc::clone(&self.store), stored_pages, PgEchoTables::new());
        let days = Day::FIRST..=Day::LAST;
        let list = action.run(&AccountId::new(account), days).await.unwrap();

        let echoes = list.pages().iter().flat_map(|page| {
            page.echoes().iter().map(|listed| {
                let place = match listed.occurrence() {
                    Some(occurrence) => format!("place {occurrence}"),
                    None => "moved".to_owned(),
                };
                let echo = listed.echo();
                let useful = if echo.is_useful() { ", useful" } else { "" };
                format!(
                    "{} -> {} {} ({place}{useful})",
                    page.day().text(),
                    echo.match_day().text(),
                    echo.quote().text()
                )
            })
        });
        (echoes.collect(), list.written_count())
    }

    pub async fn explain(&self, account: &str, day: &str) -> Option<ExplainedPage> {
        let tables = PgEchoTables::new();
        let compare = Arc::new(ComparePage::new(Arc::clone(&self.store), tables));
        let action = ExplainPage::new(Arc::clone(&self.store), tables, compare);
        action.run(&AccountId::new(account), Day::new(day).unwrap()).await.unwrap()
    }

    pub async fn owed(&self) -> OwedWork {
        let clock = Arc::clone(&self.clock) as Arc<dyn Clock>;
        let action = MeasureOwedWork::new(Arc::clone(&self.store), PgEchoTables::new(), clock);
        action.run().await.unwrap()
    }

    pub async fn react(&self, account: &str, day: &str, match_day: Option<&str>, to: Reaction) {
        let day = Day::new(day).unwrap();
        let match_day = match_day.map(|day| Day::new(day).unwrap());
        let action = SignalEchoes::new(Arc::clone(&self.store), PgEchoTables::new());
        action.run(&AccountId::new(account), day, match_day, to).await.unwrap();
    }

    async fn try_pass(&self) -> Result<Passed, ActionFailure> {
        self.worker.lock().await.run(&self.stop).await
    }

    // One pass, told as it ended.
    pub async fn pass(&self) -> String {
        Self::ended(self.try_pass().await.unwrap())
    }

    // One pass that the process dies in once its call of this step is made, or how it ended where it made none.
    pub async fn die_at(&mut self, step: &'static str) -> String {
        self.services.hold(step);
        let end = tokio::select! {
            passed = self.pass() => passed,
            () = self.services.reached() => format!("died at its {step}"),
        };

        self.restart();
        end
    }

    // Passes until one has nothing to do, each told as it ended.
    pub async fn work(&self) -> Vec<String> {
        let mut passes = Vec::new();
        loop {
            let passed = self.try_pass().await.unwrap();
            match passed {
                Passed::Derived { .. } | Passed::Reopened { .. } => {
                    passes.push(Self::ended(passed));
                }
                Passed::Idle
                | Passed::Paused { .. }
                | Passed::NoEmbedder
                | Passed::EmbedderMoving => return passes,
            }
        }
    }

    // One pass, and what happens while its call of this step is on its way.
    pub async fn work_while(
        &mut self,
        step: &'static str,
        meanwhile: impl AsyncFnOnce(&mut Self),
    ) -> String {
        let worker = Arc::clone(&self.worker);
        let mut worker = worker.lock().await;
        let stop = self.stop.clone();
        let services = Arc::clone(&self.services);
        services.hold(step);

        let (passed, ()) = tokio::join!(worker.run(&stop), async {
            services.reached().await;
            meanwhile(self).await;
            services.let_go();
        });
        match passed {
            Ok(passed) => Self::ended(passed),
            Err(_) => "failed".to_owned(),
        }
    }

    // The tables as something other than the service leaves them.
    pub async fn alter(&self, statement: &'static str) {
        sqlx::raw_sql(statement).execute(&self.pool).await.unwrap();
    }

    // How a pass ended: why its page was owed, what it did and what it made of it. A pause ends so long after the start.
    fn ended(passed: Passed) -> String {
        let (cause, work, end) = match passed {
            Passed::Derived { cause, work, end } => (cause.name(), work.name(), end),
            Passed::Reopened { accounts } => return format!("reopened {accounts}"),
            Passed::Idle => return "idle".to_owned(),
            Passed::Paused { until } => {
                return format!("paused until {} s", (until.millis() - Self::START) / 1_000);
            }
            Passed::NoEmbedder => return "no embedder".to_owned(),
            Passed::EmbedderMoving => return "embedder moving".to_owned(),
        };

        match end {
            DerivationEnd::Done { cut_count, judged } => format!(
                "{cause} {work}: {cut_count} cut, {} proposed, {} kept",
                judged.proposed_count, judged.kept_count
            ),
            DerivationEnd::Refused(refusal) => format!("{cause} {work}: {}", refusal.code()),
            DerivationEnd::Lost => format!("{cause} {work}: lost"),
        }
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
