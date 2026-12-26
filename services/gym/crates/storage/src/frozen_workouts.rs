use futures_util::TryStreamExt;
use product_gym::PRODUCT;
use product_gym::ids::{LogShareId, MovementId, RoutineId, SetId, WorkoutId};
use product_gym::movement::{Equipment, LoadCount};
use product_gym::reads::history::{HistoryMovement, HistoryWorkout};
use product_gym::reads::volume::LoadsMoved;
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Name, Reps, SetNumber};
use product_gym::workout::{Finish, LoggedSet, LoggedWorkout, Workout};
use serde::{Deserialize, Serialize};
use sync_core::id::AccountId;
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::{AdapterReport, FaultCause, StoreFault};

// A finished workout as a snapshot keeps it: what its link shows, so it has no place for a note or a plan.
#[derive(Serialize, Deserialize)]
pub struct FrozenWorkout {
    id: String,
    started_at: u64,
    finished_at: u64,
    routine: Option<String>,
    name: Option<String>,
    movements: Vec<FrozenMovement>,
    sets: Vec<FrozenSet>,
}

#[derive(Serialize, Deserialize)]
pub struct FrozenMovement {
    id: String,
    name: String,
    equipment: String,
    loads: u32,
}

#[derive(Serialize, Deserialize)]
pub struct FrozenSet {
    id: String,
    movement: String,
    number: Option<u32>,
    load_kg: f64,
    reps: u32,
    completed_at: u64,
}

impl FrozenWorkout {
    // Absent for a workout that is open, which no snapshot takes.
    pub fn new(frozen: &HistoryWorkout) -> Option<FrozenWorkout> {
        let workout = frozen.workout();
        let movements = frozen.movements().map(|movement| FrozenMovement {
            id: movement.id().as_str().to_owned(),
            name: movement.name().to_owned(),
            equipment: movement.equipment().name().to_owned(),
            loads: movement.moved().count(),
        });
        let sets = frozen.sets().iter().map(|set| FrozenSet {
            id: set.id().as_str().to_owned(),
            movement: set.movement().as_str().to_owned(),
            number: set.number().map(SetNumber::count),
            load_kg: set.load().kg(),
            reps: set.reps().count(),
            completed_at: set.completed_at().millis(),
        });

        Some(FrozenWorkout {
            id: workout.id().as_str().to_owned(),
            started_at: workout.started_at().millis(),
            finished_at: workout.finish()?.at().millis(),
            routine: workout.history_routine().map(|routine| routine.as_str().to_owned()),
            name: workout.shown_name().map(str::to_owned),
            movements: movements.collect(),
            sets: sets.collect(),
        })
    }

    // None where a value is off its bounds, which nothing written here is.
    pub fn thawed(self) -> Option<HistoryWorkout> {
        let id = WorkoutId::new(&self.id).ok()?;
        let routine = self.routine.map(|routine| RoutineId::new(&routine)).transpose().ok()?;
        let finish = Finish::new(EpochMillis::new(self.finished_at), None);
        let workout = Workout::new(id.clone(), EpochMillis::new(self.started_at))
            .with_routine(None, routine)
            .with_display_name(self.name)
            .with_finish(finish);

        let sets = self.sets.into_iter().map(|set| set.thawed(&id));
        let sets: Vec<LoggedSet> = sets.collect::<Option<_>>()?;
        let movements = self.movements.into_iter().map(FrozenMovement::thawed);
        Some(HistoryWorkout::frozen(
            LoggedWorkout::new(workout, sets),
            movements.collect::<Option<_>>()?,
        ))
    }
}

impl FrozenMovement {
    pub fn thawed(self) -> Option<HistoryMovement> {
        let equipment =
            Equipment::all().into_iter().find(|equipment| equipment.name() == self.equipment)?;
        let loads = LoadCount::new(i64::from(self.loads)).ok()?;

        Some(HistoryMovement::frozen(
            MovementId::new(&self.id).ok()?,
            Name::new(&self.name),
            equipment,
            LoadsMoved::frozen(loads),
        ))
    }
}

impl FrozenSet {
    pub fn thawed(self, workout: &WorkoutId) -> Option<LoggedSet> {
        let set = LoggedSet::new(
            SetId::new(&self.id).ok()?,
            workout.clone(),
            MovementId::new(&self.movement).ok()?,
            HeldLoad::new(self.load_kg).ok()?,
            Reps::new(i64::from(self.reps)).ok()?,
            EpochMillis::new(self.completed_at),
        );

        match self.number {
            Some(number) => Some(set.with_number(SetNumber::new(i64::from(number)).ok()?)),
            None => Some(set),
        }
    }
}

// `gym.log_share_sessions`, one row a workout a snapshot froze.
#[derive(Default)]
pub struct PgFrozenWorkouts;

impl PgFrozenWorkouts {
    pub fn new() -> PgFrozenWorkouts {
        PgFrozenWorkouts
    }

    // How many workouts one statement writes, so a long log's are not all held a second time as their documents.
    pub const WRITTEN_AT_ONCE: usize = 100;

    // Row by row, as a snapshot may be of a long log: no more of it is held than the workouts themselves.
    pub async fn find_by_share<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
        share: &LogShareId,
    ) -> Result<Vec<HistoryWorkout>, StoreFault> {
        let mut found = sqlx::query_scalar(
            "select workout::text from gym.log_share_sessions
             where account = $1 and share = $2 order by session",
        )
        .bind(account.as_str())
        .bind(share.as_str())
        .fetch(handle.connection());

        let mut workouts = Vec::new();
        while let Some(text) = found.try_next().await.map_err(store_fault)? {
            let text: String = text;
            let frozen: Option<FrozenWorkout> = serde_json::from_str(&text).ok();
            let thawed = frozen.and_then(FrozenWorkout::thawed).ok_or_else(|| {
                let column = "gym.log_share_sessions.workout";
                UnreadColumn::new(PRODUCT, column, text.as_bytes())
            });
            workouts.push(thawed?);
        }
        Ok(workouts)
    }

    pub async fn add<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
        share: &LogShareId,
        workouts: &[HistoryWorkout],
    ) -> Result<(), StoreFault> {
        for slice in workouts.chunks(Self::WRITTEN_AT_ONCE) {
            let frozen: Vec<FrozenWorkout> = slice.iter().filter_map(FrozenWorkout::new).collect();
            let sessions: Vec<&str> = frozen.iter().map(|workout| workout.id.as_str()).collect();
            let documents: Vec<String> = frozen
                .iter()
                .map(serde_json::to_string)
                .collect::<Result<_, _>>()
                .map_err(|error| AdapterReport::new(PRODUCT, &error.to_string()))
                .map_err(|report| StoreFault::Fault(FaultCause::Adapter(report)))?;

            sqlx::query(
                "insert into gym.log_share_sessions (account, share, session, workout)
                 select $1, $2, session, workout::jsonb
                 from unnest($3::text[], $4::text[]) as row (session, workout)",
            )
            .bind(account.as_str())
            .bind(share.as_str())
            .bind(sessions)
            .bind(documents)
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;
        }
        Ok(())
    }

    pub async fn remove<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
        shares: &[&str],
    ) -> Result<(), StoreFault> {
        sqlx::query(
            "delete from gym.log_share_sessions where account = $1 and share = any($2::text[])",
        )
        .bind(account.as_str())
        .bind(shares)
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }
}
