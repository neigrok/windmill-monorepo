use std::time::Duration;

use domain::batch::Batch;
use domain::clock::EpochMillis;
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};

use crate::accounts::AccountRepository;
use crate::agent_clients::AgentClientRepository;
use crate::agent_keys::AgentKeyRepository;
use crate::ai_answers::AiAnswerRepository;
use crate::apple_revokes::AppleRevokeRepository;
use crate::apple_tickets::AppleTicketRepository;
use crate::apple_walks::AppleWalkRepository;
use crate::challenges::ChallengeRepository;
use crate::connections::ConnectionRepository;
use crate::consents::ConsentRepository;
use crate::doors::DoorRepository;
use crate::entitlements::EntitlementRepository;
use crate::errors::{SaveError, StoreFault};
use crate::events::EventRepository;
use crate::feedback::FeedbackRepository;
use crate::installations::InstallationRepository;
use crate::ledger_cursor::LedgerCursorRepository;
use crate::network_counts::NetworkCountRepository;
use crate::owed_calls::OwedCallRepository;
use crate::owed_unbinds::OwedUnbindRepository;
use crate::period_grants::PeriodGrantRepository;
use crate::restore_keys::RestoreKeyRepository;
use crate::server_errors::ServerErrorRepository;
use crate::sessions::SessionRepository;
use crate::sign_in_mails::SignInMailRepository;
use crate::token_pairs::TokenPairRepository;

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

    pub fn agent_clients(&self) -> AgentClientRepository {
        AgentClientRepository::new(self.pool.clone())
    }

    pub fn agent_keys(&self) -> AgentKeyRepository {
        AgentKeyRepository::new(self.pool.clone())
    }

    pub fn apple_tickets(&self) -> AppleTicketRepository {
        AppleTicketRepository::new(self.pool.clone())
    }

    pub fn apple_walks(&self) -> AppleWalkRepository {
        AppleWalkRepository::new(self.pool.clone())
    }

    pub fn challenges(&self) -> ChallengeRepository {
        ChallengeRepository::new(self.pool.clone())
    }

    pub fn connections(&self) -> ConnectionRepository {
        ConnectionRepository::new(self.pool.clone())
    }

    pub fn consents(&self) -> ConsentRepository {
        ConsentRepository::new(self.pool.clone())
    }

    pub fn doors(&self) -> DoorRepository {
        DoorRepository::new(self.pool.clone())
    }

    pub fn apple_revokes(&self) -> AppleRevokeRepository {
        AppleRevokeRepository::new(self.pool.clone())
    }

    pub fn owed_calls(&self) -> OwedCallRepository {
        OwedCallRepository::new(self.pool.clone())
    }

    pub fn entitlements(&self) -> EntitlementRepository {
        EntitlementRepository::new(self.pool.clone())
    }

    pub fn ledger_cursor(&self) -> LedgerCursorRepository {
        LedgerCursorRepository::new(self.pool.clone())
    }

    pub fn period_grants(&self) -> PeriodGrantRepository {
        PeriodGrantRepository::new(self.pool.clone())
    }

    pub fn owed_unbinds(&self) -> OwedUnbindRepository {
        OwedUnbindRepository::new(self.pool.clone())
    }

    pub fn ai_answers(&self) -> AiAnswerRepository {
        AiAnswerRepository::new(self.pool.clone())
    }

    pub fn installations(&self) -> InstallationRepository {
        InstallationRepository::new(self.pool.clone())
    }

    pub fn network_counts(&self) -> NetworkCountRepository {
        NetworkCountRepository::new(self.pool.clone())
    }

    pub fn events(&self) -> EventRepository {
        EventRepository::new(self.pool.clone())
    }

    pub fn feedback(&self) -> FeedbackRepository {
        FeedbackRepository::new(self.pool.clone())
    }

    pub fn server_errors(&self) -> ServerErrorRepository {
        ServerErrorRepository::new(self.pool.clone())
    }

    pub fn restore_keys(&self) -> RestoreKeyRepository {
        RestoreKeyRepository::new(self.pool.clone())
    }

    pub fn sessions(&self) -> SessionRepository {
        SessionRepository::new(self.pool.clone())
    }

    pub fn sign_in_mails(&self) -> SignInMailRepository {
        SignInMailRepository::new(self.pool.clone())
    }

    pub fn token_pairs(&self) -> TokenPairRepository {
        TokenPairRepository::new(self.pool.clone())
    }

    // The whole batch or none of it. Each table is written in one order, so no two batches wait on each other in a circle.
    pub async fn commit(&self, batch: &Batch, now: EpochMillis) -> Result<(), SaveError> {
        let mut transaction = self.pool.begin().await?;

        AccountRepository::hold(&mut transaction, batch.held_accounts()).await?;
        for account in batch.accounts() {
            AccountRepository::save(&mut transaction, account).await?;
        }
        for account in batch.erased_accounts() {
            EventRepository::forget(&mut transaction, account).await?;
            FeedbackRepository::forget(&mut transaction, account).await?;
            ServerErrorRepository::forget(&mut transaction, account).await?;
            AccountRepository::erase(&mut transaction, account).await?;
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
        for walk in batch.walks() {
            AppleWalkRepository::save(&mut transaction, walk).await?;
        }
        for walk in batch.removed_walks() {
            AppleWalkRepository::remove(&mut transaction, walk).await?;
        }
        for challenge in batch.challenges() {
            ChallengeRepository::insert(&mut transaction, challenge).await?;
        }
        for challenge in batch.spent_challenges() {
            ChallengeRepository::spend(&mut transaction, challenge).await?;
        }
        for session in batch.sessions() {
            SessionRepository::save(&mut transaction, session).await?;
        }
        for session in batch.ended_sessions() {
            SessionRepository::end(&mut transaction, session, now).await?;
        }
        for key in batch.restore_keys() {
            RestoreKeyRepository::save(&mut transaction, key).await?;
        }
        for key in batch.keys() {
            AgentKeyRepository::save(&mut transaction, key).await?;
        }
        for key in batch.ended_keys() {
            AgentKeyRepository::end(&mut transaction, key, now).await?;
        }
        for client in batch.clients() {
            AgentClientRepository::insert(&mut transaction, client, now).await?;
        }
        for consent in batch.consents() {
            ConsentRepository::insert(&mut transaction, consent).await?;
        }
        for consent in batch.spent_consents() {
            ConsentRepository::spend(&mut transaction, consent).await?;
        }
        for connection in batch.connections() {
            ConnectionRepository::save(&mut transaction, connection).await?;
        }
        for connection in batch.ended_connections() {
            ConnectionRepository::end(&mut transaction, connection, now).await?;
        }
        for (account, client) in batch.forgotten_tokens() {
            TokenPairRepository::forget(&mut transaction, *account, client).await?;
        }
        for pair in batch.token_pairs() {
            TokenPairRepository::save(&mut transaction, pair).await?;
        }
        for revoke in batch.apple_revokes() {
            AppleRevokeRepository::save(&mut transaction, revoke).await?;
        }
        for revoke in batch.removed_apple_revokes() {
            AppleRevokeRepository::remove(&mut transaction, revoke).await?;
        }
        for call in batch.calls() {
            OwedCallRepository::save(&mut transaction, call).await?;
        }
        for call in batch.removed_calls() {
            OwedCallRepository::remove(&mut transaction, call).await?;
        }
        for id in batch.dropped_credentials() {
            SessionRepository::drop_ended(&mut transaction, id).await?;
            AgentKeyRepository::drop_ended(&mut transaction, id).await?;
            ConnectionRepository::drop_ended(&mut transaction, id).await?;
        }
        for owing in batch.owings() {
            OwedCallRepository::owe(&mut transaction, owing).await?;
        }
        if let Some(cursor) = batch.ledger_cursor() {
            LedgerCursorRepository::save(&mut transaction, cursor).await?;
        }
        if batch.replaces_entitlements() {
            EntitlementRepository::clear(&mut transaction).await?;
        }
        for entitlement in batch.entitlements() {
            EntitlementRepository::save(&mut transaction, entitlement).await?;
        }
        for grant in batch.grants() {
            PeriodGrantRepository::save(&mut transaction, grant).await?;
        }
        for grant in batch.removed_grants() {
            PeriodGrantRepository::remove(&mut transaction, grant).await?;
        }
        for unbind in batch.unbinds() {
            OwedUnbindRepository::save(&mut transaction, unbind).await?;
        }
        for unbind in batch.removed_unbinds() {
            OwedUnbindRepository::remove(&mut transaction, unbind).await?;
        }
        for answer in batch.answers() {
            AiAnswerRepository::save(&mut transaction, answer, now).await?;
        }
        for installation in batch.installations() {
            InstallationRepository::save(&mut transaction, installation, now).await?;
        }
        for count in batch.network_counts() {
            NetworkCountRepository::save(&mut transaction, count).await?;
        }
        for event in batch.events() {
            EventRepository::record(&mut transaction, event).await?;
        }
        for events in batch.app_events() {
            EventRepository::insert(&mut transaction, events).await?;
        }
        for event in batch.told_events() {
            EventRepository::save_told(&mut transaction, event).await?;
        }
        for feedback in batch.feedback() {
            FeedbackRepository::insert(&mut transaction, feedback).await?;
        }

        transaction.commit().await?;
        Ok(())
    }
}
