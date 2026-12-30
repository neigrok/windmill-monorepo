use domain::account::AccountId;
use domain::clock::EpochMillis;
use domain::membership::Entitlement;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// Who holds Windmill One, copied from the subscriptions' ledger.
#[derive(Clone)]
pub struct EntitlementRepository {
    pool: PgPool,
}

impl EntitlementRepository {
    const TABLE: &str = "account_entitlements";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, account: AccountId) -> Result<Option<Entitlement>, StoreFault> {
        let row: Option<EntitlementRow> = sqlx::query_as(
            "select account_id, production_access_until, sandbox_access_until, entitlement::text as statement, seq
             from account_entitlements where account_id = $1",
        )
        .bind(account.uuid())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(Entitlement::from))
    }

    pub async fn clear(connection: &mut PgConnection) -> Result<(), SaveError> {
        sqlx::query("delete from account_entitlements").execute(connection).await?;
        Ok(())
    }

    // The ledger's word replaces the last one whole. Its order is kept by the cursor, which the same batch moves.
    pub async fn save(
        connection: &mut PgConnection,
        entitlement: &Entitlement,
    ) -> Result<(), SaveError> {
        sqlx::query(
            "insert into account_entitlements
                 (account_id, production_access_until, sandbox_access_until, entitlement, seq)
             values ($1, $2, $3, $4::json, $5)
             on conflict (account_id) do update
                 set production_access_until = excluded.production_access_until,
                     sandbox_access_until = excluded.sandbox_access_until,
                     entitlement = excluded.entitlement, seq = excluded.seq",
        )
        .bind(entitlement.account().uuid())
        .bind(entitlement.production_until().map(EpochMillis::get))
        .bind(entitlement.sandbox_until().map(EpochMillis::get))
        .bind(entitlement.statement())
        .bind(entitlement.seq())
        .execute(connection)
        .await
        .map_err(|error| SaveError::new(Self::TABLE, error))?;

        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct EntitlementRow {
    account_id: Uuid,
    production_access_until: Option<i64>,
    sandbox_access_until: Option<i64>,
    statement: String,
    seq: i64,
}

impl From<EntitlementRow> for Entitlement {
    fn from(row: EntitlementRow) -> Self {
        Entitlement::new(
            AccountId::new(row.account_id),
            row.production_access_until.map(EpochMillis::new),
            row.sandbox_access_until.map(EpochMillis::new),
            row.statement,
            row.seq,
        )
    }
}
