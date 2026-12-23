use std::sync::Arc;

use binding::binding::JournalBinding;
use echoes::batch::EchoBatch;
use echoes::echo_page::EchoPage;
use echoes::errors::BatchError;
use echoes::ports::BatchWriter;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgConnection, PgPool};
use storage::echo_pages::EchoPageRow;
use storage::echo_tables::PgEchoTables;
use storage::schema::MIGRATOR;
use sync_conformance::postgres::{InPostgres, PgSection};
use sync_conformance::scratch_database::ScratchDatabase;
use sync_postgres::errors::store_fault;
use sync_postgres::store::{PgProductStorage, PgRead};
use sync_server::errors::StoreFault;

use crate::section::JournalSection;

impl PgSection for JournalSection {
    async fn seed(&self, storage: &mut PgProductStorage) -> Result<(), StoreFault> {
        sqlx::query("delete from journal.echo_pages")
            .execute(storage.connection())
            .await
            .map_err(store_fault)?;

        let mut batch = EchoBatch::new();
        self.pages.values().for_each(|page| batch.save_page(page.clone()));

        PgEchoTables::new().write(storage, &batch).await.map_err(|error| match error {
            BatchError::Conflict(moved) => StoreFault::adapter(JournalBinding::PRODUCT, &moved),
            BatchError::Fault(fault) => fault,
        })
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

// A database of the test's own with both schemas migrated, dropped after the test whether it passes or not.
pub async fn with_postgres<T>(
    test_name: &str,
    test: impl AsyncFnOnce(&InPostgres, &PgPool) -> T,
) -> T {
    let name = format!("journals_{test_name}");
    let database = ScratchDatabase::new("JOURNAL_TEST_DATABASE_URL", &name).await.unwrap();

    database
        .lend(async |options| {
            let registry = Arc::clone(JournalBinding::new().unwrap().registry());
            let stores = InPostgres::new(options, registry).await.unwrap();
            let pool = PgPoolOptions::new()
                .max_connections(4)
                .connect_with(options.clone())
                .await
                .unwrap();
            MIGRATOR.run(&pool).await.unwrap();

            let tested = test(&stores, &pool).await;

            pool.close().await;
            stores.close().await;
            tested
        })
        .await
        .unwrap()
}
