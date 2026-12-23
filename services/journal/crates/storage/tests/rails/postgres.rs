use std::sync::Arc;

use binding::binding::JournalBinding;
use binding::echo_tables::EchoPageTable;
use echoes::echo_page::EchoPage;
use sqlx::PgConnection;
use sqlx::postgres::PgPoolOptions;
use storage::echo_pages::{EchoPageRow, PgEchoPages};
use storage::schema::MIGRATOR;
use storage::spans::PgSpans;
use sync_conformance::postgres::{InPostgres, PgSection};
use sync_conformance::scratch_database::ScratchDatabase;
use sync_conformance::stores::CorpusStore;
use sync_core::json::Json;
use sync_memory::state::ServerState;
use sync_postgres::errors::store_fault;
use sync_postgres::store::{PgProductStorage, PgRead, PgStore};
use sync_server::errors::StoreFault;

use crate::section::JournalSection;

impl PgSection for JournalSection {
    async fn seed(&self, storage: &mut PgProductStorage) -> Result<(), StoreFault> {
        sqlx::query("delete from journal.echo_pages")
            .execute(storage.connection())
            .await
            .map_err(store_fault)?;

        let pages: Vec<EchoPage> = self.pages.values().cloned().collect();
        PgEchoPages::new().save(storage, &pages).await
    }

    async fn read(read: &mut PgRead) -> Result<Self, StoreFault> {
        let pages = find_all(read.connection()).await?;
        let pages = pages.into_iter().map(|page| ((page.account().clone(), page.day()), page));

        Ok(Self {
            pages: pages.collect(),
        })
    }
}

pub async fn find_all(connection: &mut PgConnection) -> Result<Vec<EchoPage>, StoreFault> {
    let found: Vec<EchoPageRow> =
        sqlx::query_as("select * from journal.echo_pages order by account, day")
            .fetch_all(connection)
            .await
            .map_err(store_fault)?;

    found.into_iter().map(|row| row.page().map_err(StoreFault::from)).collect()
}

pub fn tables() -> (PgEchoPages, PgSpans) {
    (PgEchoPages::new(), PgSpans::new())
}

// A database of the test's own with both schemas migrated, dropped after the test whether it passes or not.
pub async fn with_postgres<T>(test_name: &str, test: impl AsyncFnOnce(&InPostgres) -> T) -> T {
    let name = format!("journals_{test_name}");
    let database = ScratchDatabase::new("JOURNAL_TEST_DATABASE_URL", &name).await.unwrap();

    database
        .lend(async |options| {
            let registry = Arc::clone(JournalBinding::new().unwrap().registry());
            let stores = InPostgres::new(options, registry).await.unwrap();
            let pool = PgPoolOptions::new()
                .max_connections(1)
                .connect_with(options.clone())
                .await
                .unwrap();
            MIGRATOR.run(&pool).await.unwrap();
            pool.close().await;

            let tested = test(&stores).await;

            stores.close().await;
            tested
        })
        .await
        .unwrap()
}

pub async fn empty_store(stores: &InPostgres) -> PgStore {
    let registry = Arc::clone(JournalBinding::new().unwrap().registry());
    let state = Json::parse(br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}}"#).unwrap();
    let state = ServerState::<JournalSection>::seeded(&state, registry).unwrap();

    stores.seed(state).await.unwrap()
}
