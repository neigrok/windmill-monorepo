use binding::log_tables::{WorkoutRow, WorkoutTable};
use product_gym::PRODUCT;
use product_gym::ids::{RoutineId, WorkoutId};
use product_gym::reads::history::PageCursor;
use product_gym::time::EpochMillis;
use product_gym::workout::Span;
use sqlx::Row;
use sqlx::postgres::PgRow;
use sync_core::id::AccountId;
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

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
        WorkoutId::new(id).map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.sessions.id", id).into())
    }

    pub fn stored_row(row: &PgRow) -> Result<WorkoutRow, StoreFault> {
        let id: String = row.try_get("id").map_err(store_fault)?;
        let started_at: i64 = row.try_get("started_at").map_err(store_fault)?;
        let finished_at: Option<i64> = row.try_get("finished_at").map_err(store_fault)?;
        let routine: Option<String> = row.try_get("routine").map_err(store_fault)?;

        let routine = routine
            .map(|routine| {
                RoutineId::new(&routine)
                    .map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.sessions.routine", &routine))
            })
            .transpose()?;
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

    // An instant alone stands before every workout that began at it, as the empty id does.
    async fn find_page(
        &self,
        handle: &mut H,
        account: &AccountId,
        cursor: Option<&PageCursor>,
        count: usize,
    ) -> Result<Vec<WorkoutId>, StoreFault> {
        let at = cursor.map_or(i64::MAX, |cursor| cursor.at().millis().cast_signed());
        let workout = cursor.and_then(PageCursor::workout).map_or("", |workout| workout.as_str());

        let found: Vec<String> = sqlx::query_scalar(
            "select id from gym.sessions
             where account = $1 and (started_at, id) < ($2, $3)
             order by started_at desc, id desc limit $4",
        )
        .bind(account.as_str())
        .bind(at)
        .bind(workout)
        .bind(count as i64)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(|id| Self::stored_id(id)).collect()
    }

    async fn find_finished(
        &self,
        handle: &mut H,
        account: &AccountId,
        workouts: &[WorkoutId],
    ) -> Result<Vec<WorkoutId>, StoreFault> {
        let workouts: Vec<&str> = workouts.iter().map(|id| id.as_str()).collect();

        let found: Vec<String> = sqlx::query_scalar(
            "select id from gym.sessions
             where account = $1 and id = any($2::text[]) and finished_at is not null
             order by started_at desc, id desc",
        )
        .bind(account.as_str())
        .bind(workouts)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(|id| Self::stored_id(id)).collect()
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
