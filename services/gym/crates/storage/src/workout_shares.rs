use binding::share_tables::WorkoutShareTable;
use product_gym::PRODUCT;
use product_gym::ids::WorkoutId;
use product_gym::share::{ShareToken, WorkoutShare};
use product_gym::time::EpochMillis;
use sqlx::Row;
use sqlx::postgres::PgRow;
use sync_core::id::AccountId;
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `gym.session_shares`, keyed by the account and the workout.
#[derive(Default)]
pub struct PgWorkoutShares;

impl PgWorkoutShares {
    pub fn new() -> PgWorkoutShares {
        PgWorkoutShares
    }

    pub fn stored_row(row: &PgRow) -> Result<WorkoutShare, StoreFault> {
        let session: String = row.try_get("session").map_err(store_fault)?;
        let token: String = row.try_get("token").map_err(store_fault)?;
        let expires_at: i64 = row.try_get("expires_at").map_err(store_fault)?;

        let workout = WorkoutId::new(&session)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.session_shares.session", &session))?;
        let expires_at = EpochMillis::new(expires_at.cast_unsigned());
        Ok(WorkoutShare::new(
            workout,
            ShareToken::new(&token),
            expires_at,
        ))
    }
}

impl<H: PgHandle> WorkoutShareTable<H> for PgWorkoutShares {
    async fn find(
        &self,
        handle: &mut H,
        account: &AccountId,
        workout: &WorkoutId,
    ) -> Result<Option<WorkoutShare>, StoreFault> {
        let found = sqlx::query(
            "select session, token, expires_at from gym.session_shares
             where account = $1 and session = $2",
        )
        .bind(account.as_str())
        .bind(workout.as_str())
        .fetch_optional(handle.connection())
        .await
        .map_err(store_fault)?;

        found.as_ref().map(Self::stored_row).transpose()
    }

    async fn find_by_token(
        &self,
        handle: &mut H,
        token: &ShareToken,
    ) -> Result<Option<(AccountId, WorkoutShare)>, StoreFault> {
        let found = sqlx::query(
            "select account, session, token, expires_at from gym.session_shares where token = $1",
        )
        .bind(token.as_str())
        .fetch_optional(handle.connection())
        .await
        .map_err(store_fault)?;

        let Some(row) = found else {
            return Ok(None);
        };
        let account: String = row.try_get("account").map_err(store_fault)?;
        let owner = AccountId::new(&account)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.session_shares.account", &account))?;
        Ok(Some((owner, Self::stored_row(&row)?)))
    }

    async fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<Vec<WorkoutShare>, StoreFault> {
        let found = sqlx::query(
            "select session, token, expires_at from gym.session_shares
             where account = $1 order by session",
        )
        .bind(account.as_str())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(Self::stored_row).collect()
    }

    async fn put(
        &self,
        handle: &mut H,
        account: &AccountId,
        share: &WorkoutShare,
    ) -> Result<(), StoreFault> {
        sqlx::query(
            "insert into gym.session_shares (account, session, token, expires_at)
             values ($1, $2, $3, $4)
             on conflict (account, session) do update
             set token = excluded.token, expires_at = excluded.expires_at",
        )
        .bind(account.as_str())
        .bind(share.workout().as_str())
        .bind(share.token().as_str())
        .bind(share.expires_at().millis().cast_signed())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    async fn remove(
        &self,
        handle: &mut H,
        account: &AccountId,
        workout: &WorkoutId,
    ) -> Result<(), StoreFault> {
        sqlx::query("delete from gym.session_shares where account = $1 and session = $2")
            .bind(account.as_str())
            .bind(workout.as_str())
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}
