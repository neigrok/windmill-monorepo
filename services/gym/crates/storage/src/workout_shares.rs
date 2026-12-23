use binding::share_tables::WorkoutShareTable;
use domain::ids::WorkoutId;
use domain::share::{ShareToken, WorkoutShare};
use domain::time::EpochMillis;
use sqlx::Row;
use sync_core::id::AccountId;
use sync_postgres::errors::store_fault;
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `gym.session_shares`, keyed by the account and the workout.
#[derive(Default)]
pub struct PgWorkoutShares;

impl PgWorkoutShares {
    pub fn new() -> PgWorkoutShares {
        PgWorkoutShares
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
            "select token, expires_at from gym.session_shares where account = $1 and session = $2",
        )
        .bind(account.as_str())
        .bind(workout.as_str())
        .fetch_optional(handle.connection())
        .await
        .map_err(store_fault)?;

        let Some(row) = found else {
            return Ok(None);
        };
        let token: String = row.try_get("token").map_err(store_fault)?;
        let expires_at: i64 = row.try_get("expires_at").map_err(store_fault)?;
        Ok(Some(WorkoutShare::new(
            workout.clone(),
            ShareToken::new(&token),
            EpochMillis::new(expires_at.cast_unsigned()),
        )))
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
