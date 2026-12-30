use std::collections::{BTreeMap, BTreeSet};

use binding::log_tables::SetTable;
use futures_util::TryStreamExt;
use product_gym::PRODUCT;
use product_gym::ids::{MovementId, SetId, WorkoutId};
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Reps, SetNumber};
use product_gym::workout::LoggedSet;
use sqlx::Row;
use sqlx::postgres::PgRow;
use sync_core::id::AccountId;
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `gym.sets`, keyed by the account and the set. A load travels as text, so it keeps its digits. No set lacks a number.
#[derive(Default)]
pub struct PgSets;

impl PgSets {
    pub fn new() -> PgSets {
        PgSets
    }

    pub fn stored_workout(id: &str) -> Result<WorkoutId, StoreFault> {
        WorkoutId::new(id).map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.sets.session", id).into())
    }

    pub fn stored_movement(id: &str) -> Result<MovementId, StoreFault> {
        MovementId::new(id)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.sets.exercise", id).into())
    }

    pub fn stored_set(row: &PgRow) -> Result<LoggedSet, StoreFault> {
        let id: String = row.try_get("id").map_err(store_fault)?;
        let workout: String = row.try_get("session").map_err(store_fault)?;
        let movement: String = row.try_get("exercise").map_err(store_fault)?;
        let number: i32 = row.try_get("number").map_err(store_fault)?;
        let load: String = row.try_get("load_kg").map_err(store_fault)?;
        let reps: i32 = row.try_get("reps").map_err(store_fault)?;
        let completed_at: i64 = row.try_get("completed_at").map_err(store_fault)?;

        let read_load = load.parse().ok().and_then(|kg| HeldLoad::new(kg).ok());
        let set = LoggedSet::new(
            SetId::new(&id).map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.sets.id", &id))?,
            Self::stored_workout(&workout)?,
            Self::stored_movement(&movement)?,
            read_load
                .ok_or_else(|| UnreadColumn::new(PRODUCT, "gym.sets.load_kg", load.as_bytes()))?,
            Reps::new(i64::from(reps)).map_err(|_| {
                UnreadColumn::new(PRODUCT, "gym.sets.reps", reps.to_string().as_bytes())
            })?,
            EpochMillis::new(completed_at.cast_unsigned()),
        );
        let number = SetNumber::new(i64::from(number))
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.sets.number", &number.to_string()))?;
        Ok(set.with_number(number))
    }
}

impl<H: PgHandle> SetTable<H> for PgSets {
    async fn find_by_workouts(
        &self,
        handle: &mut H,
        account: &AccountId,
        workouts: &[WorkoutId],
    ) -> Result<Vec<LoggedSet>, StoreFault> {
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

        found.iter().map(Self::stored_set).collect()
    }

    async fn find_workouts_by_movements(
        &self,
        handle: &mut H,
        account: &AccountId,
        movements: &[MovementId],
    ) -> Result<BTreeMap<MovementId, BTreeSet<WorkoutId>>, StoreFault> {
        let movements: Vec<&str> = movements.iter().map(|id| id.as_str()).collect();

        let found: Vec<(String, String)> = sqlx::query_as(
            "select distinct exercise, session from gym.sets
             where account = $1 and exercise = any($2::text[])",
        )
        .bind(account.as_str())
        .bind(movements)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let mut workouts: BTreeMap<MovementId, BTreeSet<WorkoutId>> = BTreeMap::new();
        for (movement, workout) in &found {
            let movement = Self::stored_movement(movement)?;
            workouts.entry(movement).or_default().insert(Self::stored_workout(workout)?);
        }
        Ok(workouts)
    }

    // Row by row, as a whole log is long: no more of it is held than the sets themselves.
    async fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<Vec<LoggedSet>, StoreFault> {
        let mut found = sqlx::query(
            "select id, session, exercise, number, load_kg::text as load_kg, reps, completed_at
             from gym.sets where account = $1 order by id",
        )
        .bind(account.as_str())
        .fetch(handle.connection());

        let mut sets = Vec::new();
        while let Some(row) = found.try_next().await.map_err(store_fault)? {
            sets.push(Self::stored_set(&row)?);
        }
        Ok(sets)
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
        sets: &[LoggedSet],
    ) -> Result<(), StoreFault> {
        if sets.is_empty() {
            return Ok(());
        }

        let ids: Vec<&str> = sets.iter().map(|set| set.id().as_str()).collect();
        let workouts: Vec<&str> = sets.iter().map(|set| set.workout().as_str()).collect();
        let movements: Vec<&str> = sets.iter().map(|set| set.movement().as_str()).collect();
        let numbers: Vec<Option<i64>> =
            sets.iter().map(|set| set.number().map(|number| i64::from(number.count()))).collect();
        let loads: Vec<String> = sets.iter().map(|set| set.load().kg().to_string()).collect();
        let reps: Vec<i64> = sets.iter().map(|set| i64::from(set.reps().count())).collect();
        let completed: Vec<i64> =
            sets.iter().map(|set| set.completed_at().millis().cast_signed()).collect();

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
