use std::collections::BTreeMap;
use std::sync::Arc;

use binding::binding::GymTables;
use binding::log_tables::{SetTable, WorkoutRow, WorkoutTable};
use binding::receipts::{Receipt, ReceiptKind, ReceiptTable};
use product_gym::workout::LoggedSet;
use sqlx::postgres::PgPoolOptions;
use sqlx::{AssertSqlSafe, Executor, Row};
use storage::frozen_workouts::PgFrozenWorkouts;
use storage::log_shares::PgLogShares;
use storage::receipts::PgReceipts;
use storage::schema::MIGRATOR;
use storage::sets::PgSets;
use storage::workouts::PgWorkouts;
use sync_conformance::postgres::{InPostgres, PgSection};
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::id::AccountId;
use sync_postgres::errors::store_fault;
use sync_postgres::store::{PgProductStorage, PgRead};
use sync_server::errors::StoreFault;

use crate::section::GymSection;

impl PgSection for GymSection {
    async fn seed(&self, storage: &mut PgProductStorage) -> Result<(), StoreFault> {
        for table in ["gym.sessions", "gym.sets", "gym.receipts"] {
            let delete = AssertSqlSafe(format!("delete from {table}"));
            storage.connection().execute(delete).await.map_err(store_fault)?;
        }

        let mut workouts: BTreeMap<&AccountId, Vec<WorkoutRow>> = BTreeMap::new();
        for ((account, _), row) in &self.workouts {
            workouts.entry(account).or_default().push(row.clone());
        }
        for (account, rows) in &workouts {
            PgWorkouts::new().put(storage, account, rows).await?;
        }

        let mut sets: BTreeMap<&AccountId, Vec<LoggedSet>> = BTreeMap::new();
        for ((account, _), row) in &self.sets {
            sets.entry(account).or_default().push(row.clone());
        }
        for (account, rows) in &sets {
            PgSets::new().put(storage, account, rows).await?;
        }

        let mut receipts: BTreeMap<&AccountId, Vec<Receipt>> = BTreeMap::new();
        for ((account, _, _), receipt) in &self.receipts {
            receipts.entry(account).or_default().push(receipt.clone());
        }
        for (account, receipts) in &receipts {
            PgReceipts::new().add(storage, account, receipts).await?;
        }
        Ok(())
    }

    async fn read(read: &mut PgRead) -> Result<Self, StoreFault> {
        let accounts: Vec<String> = sqlx::query_scalar(
            "select account from gym.sessions union select account from gym.sets
             union select account from gym.receipts",
        )
        .fetch_all(read.connection())
        .await
        .map_err(store_fault)?;

        let mut held = Self::default();
        for account in &accounts {
            let account = AccountId::new(account).unwrap();
            for row in PgWorkouts::new().find_all(read, &account).await? {
                held.workouts.insert((account.clone(), row.id().clone()), row);
            }
            for row in PgSets::new().find_all(read, &account).await? {
                held.sets.insert((account.clone(), row.id().clone()), row);
            }

            for kind in ReceiptKind::ALL {
                let kept = sqlx::query(
                    "select id, digest, result from gym.receipts where account = $1 and kind = $2",
                )
                .bind(account.as_str())
                .bind(kind.name())
                .fetch_all(read.connection())
                .await
                .map_err(store_fault)?;
                for row in &kept {
                    let id: String = row.try_get("id").map_err(store_fault)?;
                    let receipt = PgReceipts::stored_receipt(kind, &id, row)?;
                    held.receipts.insert((account.clone(), kind, id.into()), receipt);
                }
            }
        }
        Ok(held)
    }
}

pub fn tables() -> GymTables<PgWorkouts, PgSets, PgReceipts, PgLogShares> {
    GymTables::new(
        PgWorkouts::new(),
        PgSets::new(),
        PgReceipts::new(),
        PgLogShares::new(PgFrozenWorkouts::new()),
    )
}

// A database of the test's own with both schemas migrated, dropped after the test whether it passes or not.
pub async fn with_postgres<T>(test_name: &str, test: impl AsyncFnOnce(&InPostgres) -> T) -> T {
    let name = format!("gyms_rails_{test_name}");
    let database = ScratchDatabase::new("GYM_TEST_DATABASE_URL", &name).await.unwrap();

    database
        .lend(async |options| {
            let registry = Arc::clone(GymSection::binding().registry());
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
