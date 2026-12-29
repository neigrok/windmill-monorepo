use std::time::Duration;

use domain::batch::Batch;
use domain::clock::EpochMillis;
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};

use crate::accounts::AccountRepository;
use crate::apple_tickets::AppleTicketRepository;
use crate::doors::DoorRepository;
use crate::errors::{SaveError, StoreFault};
use crate::owed_calls::OwedCallRepository;
use crate::sessions::SessionRepository;
use crate::sign_in_mails::SignInMailRepository;

static MIGRATIONS: Migrator = sqlx::migrate!("../../migrations");

// The accounts' own database, which every repository reads and one batch at a time writes.
#[derive(Clone)]
pub struct Database {
    pool: PgPool,
}

impl Database {
    const ACQUIRE_BOUND: Duration = Duration::from_secs(5);
    // No statement holds a connection past this, whatever it waits on.
    const STATEMENT_BOUND: (&str, &str) = ("statement_timeout", "10s");

    pub async fn open(options: PgConnectOptions, connections: u32) -> Result<Self, StoreFault> {
        let pool = PgPoolOptions::new()
            .max_connections(connections)
            .acquire_timeout(Self::ACQUIRE_BOUND)
            .connect_with(options.options([Self::STATEMENT_BOUND]))
            .await?;

        Ok(Self { pool })
    }

    pub async fn migrate(&self) -> Result<(), MigrateError> {
        MIGRATIONS.run(&self.pool).await
    }

    pub async fn check(&self) -> Result<(), StoreFault> {
        sqlx::query("select 1").execute(&self.pool).await?;
        Ok(())
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }

    pub fn accounts(&self) -> AccountRepository {
        AccountRepository::new(self.pool.clone())
    }

    pub fn apple_tickets(&self) -> AppleTicketRepository {
        AppleTicketRepository::new(self.pool.clone())
    }

    pub fn doors(&self) -> DoorRepository {
        DoorRepository::new(self.pool.clone())
    }

    pub fn sessions(&self) -> SessionRepository {
        SessionRepository::new(self.pool.clone())
    }

    pub fn sign_in_mails(&self) -> SignInMailRepository {
        SignInMailRepository::new(self.pool.clone())
    }

    // The whole batch or none of it. Each table is written in one order, so no two batches wait on each other in a circle.
    pub async fn commit(&self, batch: &Batch, now: EpochMillis) -> Result<(), SaveError> {
        let mut transaction = self.pool.begin().await?;

        for account in batch.accounts() {
            AccountRepository::save(&mut transaction, account).await?;
        }
        for mail in batch.mails() {
            SignInMailRepository::save(&mut transaction, mail).await?;
        }
        for door in batch.doors() {
            DoorRepository::save(&mut transaction, door).await?;
        }
        for door in batch.removed_doors() {
            DoorRepository::remove(&mut transaction, door).await?;
        }
        for ticket in batch.tickets() {
            AppleTicketRepository::save(&mut transaction, ticket).await?;
        }
        for session in batch.sessions() {
            SessionRepository::save(&mut transaction, session).await?;
        }
        for session in batch.ended_sessions() {
            SessionRepository::end(&mut transaction, session, now).await?;
        }
        for owing in batch.owings() {
            OwedCallRepository::owe(&mut transaction, owing).await?;
        }

        transaction.commit().await?;
        Ok(())
    }
}
