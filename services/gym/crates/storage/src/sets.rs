use std::collections::BTreeMap;

use binding::log_tables::{SetRow, SetTable};
use domain::PRODUCT;
use domain::ids::{MovementId, SetId, WorkoutId};
use domain::time::EpochMillis;
use domain::values::{HeldLoad, Reps, SetNumber};
use sqlx::Row;
use sqlx::postgres::PgRow;
use sync_core::id::AccountId;
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `gym.sets`, keyed by the account and the set. A load travels as text, so a numeric keeps each digit it was given.
#[derive(Default)]
pub struct PgSets;

impl PgSets {
    pub fn new() -> PgSets {
        PgSets
    }

    pub fn stored_row(row: &PgRow) -> Result<SetRow, StoreFault> {
        let id: String = row.try_get("id").map_err(store_fault)?;
        let workout: String = row.try_get("session").map_err(store_fault)?;
        let movement: String = row.try_get("exercise").map_err(store_fault)?;
        let number: i32 = row.try_get("number").map_err(store_fault)?;
        let load: String = row.try_get("load_kg").map_err(store_fault)?;
        let reps: i32 = row.try_get("reps").map_err(store_fault)?;
        let completed_at: i64 = row.try_get("completed_at").map_err(store_fault)?;

        let read_load = load.parse().ok().and_then(|kg| HeldLoad::new(kg).ok());
        Ok(SetRow::new(
            SetId::new(&id).map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.sets.id", &id))?,
            WorkoutId::new(&workout)
                .map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.sets.session", &workout))?,
            MovementId::new(&movement)
                .map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.sets.exercise", &movement))?,
            SetNumber::new(i64::from(number)).map_err(|_| {
                UnreadColumn::quoted(PRODUCT, "gym.sets.number", &number.to_string())
            })?,
            read_load
                .ok_or_else(|| UnreadColumn::new(PRODUCT, "gym.sets.load_kg", load.as_bytes()))?,
            Reps::new(i64::from(reps)).map_err(|_| {
                UnreadColumn::new(PRODUCT, "gym.sets.reps", reps.to_string().as_bytes())
            })?,
            EpochMillis::new(completed_at.cast_unsigned()),
        ))
    }
}

impl<H: PgHandle> SetTable<H> for PgSets {
    async fn find_by_workouts(
        &self,
        handle: &mut H,
        account: &AccountId,
        workouts: &[WorkoutId],
    ) -> Result<Vec<SetRow>, StoreFault> {
        let workouts: Vec<&str> = workouts.iter().map(|id| id.as_str()).collect();

        let found = sqlx::query(
            "select id, session, exercise, number, load_kg::text as load_kg, reps, completed_at
             from gym.sets where account = $1 and session = any($2::text[]) order by id",
        )
        .bind(account.as_str())
        .bind(workouts)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(Self::stored_row).collect()
    }

    async fn find_by_movements(
        &self,
        handle: &mut H,
        account: &AccountId,
        movements: &[MovementId],
    ) -> Result<Vec<SetRow>, StoreFault> {
        let movements: Vec<&str> = movements.iter().map(|id| id.as_str()).collect();

        let found = sqlx::query(
            "select id, session, exercise, number, load_kg::text as load_kg, reps, completed_at
             from gym.sets where account = $1 and exercise = any($2::text[]) order by id",
        )
        .bind(account.as_str())
        .bind(movements)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(Self::stored_row).collect()
    }

    async fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<Vec<SetRow>, StoreFault> {
        let found = sqlx::query(
            "select id, session, exercise, number, load_kg::text as load_kg, reps, completed_at
             from gym.sets where account = $1 order by id",
        )
        .bind(account.as_str())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(Self::stored_row).collect()
    }

    async fn count_by_movements(
        &self,
        handle: &mut H,
        account: &AccountId,
        movements: &[MovementId],
    ) -> Result<BTreeMap<MovementId, usize>, StoreFault> {
        if movements.is_empty() {
            return Ok(BTreeMap::new());
        }

        let named: Vec<&str> = movements.iter().map(|id| id.as_str()).collect();
        let counted: Vec<(String, i64)> = sqlx::query_as(
            "select exercise, count(*) from gym.sets
             where account = $1 and exercise = any($2::text[]) group by exercise",
        )
        .bind(account.as_str())
        .bind(named)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let counts = movements.iter().filter_map(|movement| {
            let (_, count) = counted.iter().find(|(name, _)| name == movement.as_str())?;
            Some((
                movement.clone(),
                usize::try_from(*count).unwrap_or_default(),
            ))
        });
        Ok(counts.collect())
    }

    async fn put(
        &self,
        handle: &mut H,
        account: &AccountId,
        rows: &[SetRow],
    ) -> Result<(), StoreFault> {
        if rows.is_empty() {
            return Ok(());
        }

        let ids: Vec<&str> = rows.iter().map(|row| row.id().as_str()).collect();
        let workouts: Vec<&str> = rows.iter().map(|row| row.workout().as_str()).collect();
        let movements: Vec<&str> = rows.iter().map(|row| row.movement().as_str()).collect();
        let numbers: Vec<i64> = rows.iter().map(|row| i64::from(row.number().count())).collect();
        let loads: Vec<String> = rows.iter().map(|row| row.load().kg().to_string()).collect();
        let reps: Vec<i64> = rows.iter().map(|row| i64::from(row.reps().count())).collect();
        let completed: Vec<i64> =
            rows.iter().map(|row| row.completed_at().millis().cast_signed()).collect();

        sqlx::query(
            "insert into gym.sets
               (account, id, session, exercise, number, load_kg, reps, completed_at)
             select $1, id, session, exercise, number, load_kg::numeric, reps, completed_at
             from unnest($2::text[], $3::text[], $4::text[], $5::int8[], $6::text[], $7::int8[], $8::int8[])
               as row (id, session, exercise, number, load_kg, reps, completed_at)
             on conflict (account, id) do update
             set session = excluded.session, exercise = excluded.exercise, number = excluded.number,
                 load_kg = excluded.load_kg, reps = excluded.reps,
                 completed_at = excluded.completed_at",
        )
        .bind(account.as_str())
        .bind(ids)
        .bind(workouts)
        .bind(movements)
        .bind(numbers)
        .bind(loads)
        .bind(reps)
        .bind(completed)
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    async fn remove(
        &self,
        handle: &mut H,
        account: &AccountId,
        ids: &[SetId],
    ) -> Result<(), StoreFault> {
        if ids.is_empty() {
            return Ok(());
        }

        let ids: Vec<&str> = ids.iter().map(|id| id.as_str()).collect();

        sqlx::query("delete from gym.sets where account = $1 and id = any($2::text[])")
            .bind(account.as_str())
            .bind(ids)
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }

    async fn erase(&self, handle: &mut H, account: &AccountId) -> Result<(), StoreFault> {
        sqlx::query("delete from gym.sets where account = $1")
            .bind(account.as_str())
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}
