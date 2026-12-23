use binding::log_tables::{WorkoutRow, WorkoutTable};
use domain::ids::{RoutineId, WorkoutId};
use domain::time::EpochMillis;
use domain::workout::Span;
use sqlx::Row;
use sqlx::postgres::PgRow;
use sync_core::id::AccountId;
use sync_postgres::errors::store_fault;
use sync_server::errors::StoreFault;

use crate::errors::UnreadColumn;
use crate::schema::PgHandle;

// `gym.sessions`, keyed by the account and the workout.
#[derive(Default)]
pub struct PgWorkouts;

impl PgWorkouts {
    // The span is the index's own expression: a workout that ends as it starts lasts a millisecond.
    pub const FIRST_CROSSED: &'static str = "with crossed as materialized (
             select id, started_at from gym.sessions
             where account = $1 and finished_at is not null and id <> $4
               and int8range(started_at, greatest(finished_at, started_at + 1))
                   && int8range($2, greatest($3, $2 + 1))
         )
         select id from crossed order by started_at, id limit 1";

    pub fn new() -> PgWorkouts {
        PgWorkouts
    }

    pub fn stored_id(id: &str) -> Result<WorkoutId, StoreFault> {
        WorkoutId::new(id).map_err(|_| UnreadColumn::new("gym.sessions.id", id).into())
    }

    pub fn stored_row(row: &PgRow) -> Result<WorkoutRow, StoreFault> {
        let id: String = row.try_get("id").map_err(store_fault)?;
        let started_at: i64 = row.try_get("started_at").map_err(store_fault)?;
        let finished_at: Option<i64> = row.try_get("finished_at").map_err(store_fault)?;
        let routine: Option<String> = row.try_get("routine").map_err(store_fault)?;

        let routine = match routine {
            Some(routine) => {
                let read = RoutineId::new(&routine);
                Some(read.map_err(|_| UnreadColumn::new("gym.sessions.routine", &routine))?)
            }
            None => None,
        };
        Ok(WorkoutRow::new(
            Self::stored_id(&id)?,
            EpochMillis::new(started_at.cast_unsigned()),
            finished_at.map(|at| EpochMillis::new(at.cast_unsigned())),
            routine,
        ))
    }
}

impl<H: PgHandle> WorkoutTable<H> for PgWorkouts {
    async fn find_open(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<Vec<WorkoutId>, StoreFault> {
        let found: Vec<String> = sqlx::query_scalar(
            "select id from gym.sessions where account = $1 and finished_at is null order by id",
        )
        .bind(account.as_str())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(|id| Self::stored_id(id)).collect()
    }

    async fn find_first_crossed(
        &self,
        handle: &mut H,
        account: &AccountId,
        span: Span,
        own: &WorkoutId,
    ) -> Result<Option<WorkoutId>, StoreFault> {
        let found: Option<String> = sqlx::query_scalar(Self::FIRST_CROSSED)
            .bind(account.as_str())
            .bind(span.started_at().millis().cast_signed())
            .bind(span.finished_at().millis().cast_signed())
            .bind(own.as_str())
            .fetch_optional(handle.connection())
            .await
            .map_err(store_fault)?;

        found.map(|id| Self::stored_id(&id)).transpose()
    }

    async fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<Vec<WorkoutRow>, StoreFault> {
        let found = sqlx::query(
            "select id, started_at, finished_at, routine from gym.sessions
             where account = $1 order by id",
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
        rows: &[WorkoutRow],
    ) -> Result<(), StoreFault> {
        if rows.is_empty() {
            return Ok(());
        }

        let ids: Vec<&str> = rows.iter().map(|row| row.id().as_str()).collect();
        let started: Vec<i64> =
            rows.iter().map(|row| row.started_at().millis().cast_signed()).collect();
        let finished: Vec<Option<i64>> =
            rows.iter().map(|row| row.finished_at().map(|at| at.millis().cast_signed())).collect();
        let routines: Vec<Option<&str>> =
            rows.iter().map(|row| row.routine().map(|routine| routine.as_str())).collect();

        sqlx::query(
            "insert into gym.sessions (account, id, started_at, finished_at, routine)
             select $1, id, started_at, finished_at, routine
             from unnest($2::text[], $3::int8[], $4::int8[], $5::text[])
               as row (id, started_at, finished_at, routine)
             on conflict (account, id) do update
             set started_at = excluded.started_at, finished_at = excluded.finished_at,
                 routine = excluded.routine",
        )
        .bind(account.as_str())
        .bind(ids)
        .bind(started)
        .bind(finished)
        .bind(routines)
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    async fn remove(
        &self,
        handle: &mut H,
        account: &AccountId,
        ids: &[WorkoutId],
    ) -> Result<(), StoreFault> {
        if ids.is_empty() {
            return Ok(());
        }

        let ids: Vec<&str> = ids.iter().map(|id| id.as_str()).collect();

        sqlx::query("delete from gym.sessions where account = $1 and id = any($2::text[])")
            .bind(account.as_str())
            .bind(ids)
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }

    async fn erase(&self, handle: &mut H, account: &AccountId) -> Result<(), StoreFault> {
        sqlx::query("delete from gym.sessions where account = $1")
            .bind(account.as_str())
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}
