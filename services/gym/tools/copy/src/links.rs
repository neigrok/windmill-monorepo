use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

use product_gym::ids::{LogShareId, MovementId, RoutineId, SetId, WorkoutId};
use product_gym::movement::{Equipment, LoadCount};
use product_gym::reads::history::{HistoryMovement, HistoryWorkout};
use product_gym::reads::volume::LoadsMoved;
use product_gym::share::{LogShare, ShareMode, ShareScope, ShareToken, WorkoutShare};
use product_gym::time::{EpochMillis, Period};
use product_gym::values::{HeldLoad, Name, Reps, SetNumber};
use product_gym::workout::{Finish, LoggedSet, LoggedWorkout, Workout};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use sync_core::id::AccountId;

use crate::errors::{CopyError, Finding};

// A link to a workout as the C++ server's row tells it.
#[derive(PartialEq, Eq)]
pub struct SourceWorkoutLink {
    token: ShareToken,
    expires_at: i64,
}

impl SourceWorkoutLink {
    pub fn read(row: &PgRow) -> Result<SourceWorkoutLink, sqlx::Error> {
        Ok(SourceWorkoutLink {
            token: ShareToken::new(row.try_get("token")?),
            expires_at: row.try_get("expires_at")?,
        })
    }

    // The link as the service takes it, or the rule it breaks.
    pub fn share(&self, workout: &str) -> Result<WorkoutShare, Box<dyn Error>> {
        let workout = WorkoutId::new(workout)?;
        let token = SourceLinks::opening_token(&self.token)?;
        let expires_at = EpochMillis::entered(self.expires_at)?;

        Ok(WorkoutShare::new(workout, token, expires_at))
    }
}

impl From<&WorkoutShare> for SourceWorkoutLink {
    fn from(share: &WorkoutShare) -> Self {
        Self {
            token: share.token().clone(),
            expires_at: share.expires_at().millis().cast_signed(),
        }
    }
}

// A link to a log as the C++ server's row tells it, with the workouts it froze by their ids.
#[derive(PartialEq)]
pub struct SourceLogLink {
    token: ShareToken,
    mode: String,
    period: Option<(i64, i64)>,
    created_at: i64,
    expires_at: i64,
    is_revoked: bool,
    frozen: BTreeMap<String, SourceWorkout>,
}

impl SourceLogLink {
    pub fn read(
        row: &PgRow,
        frozen: BTreeMap<String, SourceWorkout>,
    ) -> Result<SourceLogLink, sqlx::Error> {
        let period = match row.try_get("is_range")? {
            true => Some((row.try_get("from_ms")?, row.try_get("until_ms")?)),
            false => None,
        };

        Ok(SourceLogLink {
            token: ShareToken::new(row.try_get("token")?),
            mode: row.try_get("mode")?,
            period,
            created_at: row.try_get("created_ms")?,
            expires_at: row.try_get("expires_ms")?,
            is_revoked: row.try_get("is_revoked")?,
            frozen,
        })
    }

    pub fn new(share: &LogShare, frozen: &[HistoryWorkout]) -> SourceLogLink {
        let period = match share.scope() {
            ShareScope::All => None,
            ShareScope::Range(period) => Some((
                period.from().millis().cast_signed(),
                period.until().millis().cast_signed(),
            )),
        };
        let frozen = frozen.iter().map(|workout| {
            let id = workout.workout().id().as_str().to_owned();
            (id, SourceWorkout::from(workout))
        });

        SourceLogLink {
            token: share.token().clone(),
            mode: share.mode().name().to_owned(),
            period,
            created_at: share.created_at().millis().cast_signed(),
            expires_at: share.expires_at().millis().cast_signed(),
            is_revoked: share.is_revoked(),
            frozen: frozen.collect(),
        }
    }

    // The link as the service takes it, or the rule it breaks.
    pub fn share(&self, id: &str) -> Result<LogShare, Box<dyn Error>> {
        let id = LogShareId::new(id)?;
        let token = SourceLinks::opening_token(&self.token)?;
        let mode = ShareMode::all().into_iter().find(|mode| mode.name() == self.mode);
        let mode = mode.ok_or("the service knows no such mode")?;
        let scope = match self.period {
            Some((from, until)) => {
                let from = EpochMillis::new(from.cast_unsigned());
                let until = EpochMillis::new(until.cast_unsigned());
                let period = Period::new(from, until);
                ShareScope::Range(period.map_err(|_| "its range is no period of the service's")?)
            }
            None => ShareScope::All,
        };
        let created_at = EpochMillis::entered(self.created_at)?;
        let expires_at = EpochMillis::entered(self.expires_at)?;

        let share = LogShare::new(id, token, mode, scope, created_at, expires_at);
        Ok(share.with_revoked(self.is_revoked))
    }

    // What the link froze as the service keeps it, or the first workout it does not take and why.
    pub fn frozen_workouts(&self) -> Result<Vec<HistoryWorkout>, Box<dyn Error>> {
        let workouts = self.frozen.iter().map(|(id, workout)| {
            let thawed = workout.thawed(id);
            thawed.map_err(|rule| format!("its frozen workout {id:?}: {rule}").into())
        });
        workouts.collect()
    }
}

// A workout as a snapshot froze it, with its sets by their ids. It never held a note.
#[derive(PartialEq)]
pub struct SourceWorkout {
    started_at: i64,
    finished_at: Option<i64>,
    routine: Option<String>,
    name: Option<String>,
    sets: BTreeMap<String, SourceSet>,
}

impl SourceWorkout {
    pub fn read(
        row: &PgRow,
        sets: BTreeMap<String, SourceSet>,
    ) -> Result<SourceWorkout, sqlx::Error> {
        Ok(SourceWorkout {
            started_at: row.try_get("started_at")?,
            finished_at: row.try_get("finished_at")?,
            routine: row.try_get("routine")?,
            name: row.try_get("name")?,
            sets,
        })
    }

    pub fn thawed(&self, id: &str) -> Result<HistoryWorkout, Box<dyn Error>> {
        let id = WorkoutId::new(id)?;
        let routine = self.routine.as_deref().map(RoutineId::new).transpose()?;
        let finished_at = self.finished_at.ok_or("it is not finished")?;
        let workout = Workout::new(id.clone(), EpochMillis::entered(self.started_at)?)
            .with_routine(None, routine)
            .with_display_name(self.name.clone())
            .with_finish(Finish::new(EpochMillis::entered(finished_at)?, None));

        let mut sets = Vec::new();
        let mut movements = Vec::new();
        for (set_id, set) in &self.sets {
            let named = |rule: Box<dyn Error>| format!("set {set_id:?}: {rule}");
            sets.push(set.logged_set(set_id, &id).map_err(named)?);
            movements.extend(set.history_movement().map_err(named)?);
        }

        let logged = LoggedWorkout::new(workout, sets);
        Ok(HistoryWorkout::frozen(logged, movements))
    }
}

impl From<&HistoryWorkout> for SourceWorkout {
    fn from(frozen: &HistoryWorkout) -> Self {
        let workout = frozen.workout();
        let finished_at = workout.finish().map(|finish| finish.at().millis().cast_signed());
        let sets = frozen.sets().iter().map(|set| {
            let movement = frozen.movement(set.movement());
            let id = set.id().as_str().to_owned();
            (id, SourceSet::new(set, movement))
        });

        Self {
            started_at: workout.started_at().millis().cast_signed(),
            finished_at,
            routine: workout.history_routine().map(|routine| routine.as_str().to_owned()),
            name: workout.shown_name().map(str::to_owned),
            sets: sets.collect(),
        }
    }
}

// A set as a snapshot froze it, beside what its movement was then: none where the movement no longer resolved.
#[derive(PartialEq)]
pub struct SourceSet {
    movement: String,
    number: Option<i64>,
    load_kg: f64,
    reps: i64,
    completed_at: i64,
    shown: Option<SourceMovement>,
}

// A movement by its name, its equipment and how many times over a set of it moves its load.
#[derive(PartialEq, Eq)]
pub struct SourceMovement {
    name: String,
    equipment: String,
    loads: i64,
}

impl SourceSet {
    pub fn read(row: &PgRow) -> Result<SourceSet, sqlx::Error> {
        let shown = match row.try_get("name")? {
            Some(name) => Some(SourceMovement {
                name,
                equipment: row.try_get("equipment")?,
                loads: row.try_get("loads")?,
            }),
            None => None,
        };

        Ok(SourceSet {
            movement: row.try_get("movement")?,
            number: row.try_get("number")?,
            load_kg: row.try_get("load_kg")?,
            reps: row.try_get("reps")?,
            completed_at: row.try_get("completed_at")?,
            shown,
        })
    }

    pub fn new(set: &LoggedSet, movement: Option<&HistoryMovement>) -> SourceSet {
        let shown = movement.map(|movement| SourceMovement {
            name: movement.name().to_owned(),
            equipment: movement.equipment().name().to_owned(),
            loads: i64::from(movement.moved().count()),
        });

        SourceSet {
            movement: set.movement().as_str().to_owned(),
            number: set.number().map(|number| i64::from(number.count())),
            load_kg: set.load().kg(),
            reps: i64::from(set.reps().count()),
            completed_at: set.completed_at().millis().cast_signed(),
            shown,
        }
    }

    pub fn logged_set(&self, id: &str, workout: &WorkoutId) -> Result<LoggedSet, Box<dyn Error>> {
        let set = LoggedSet::new(
            SetId::new(id)?,
            workout.clone(),
            MovementId::new(&self.movement)?,
            HeldLoad::new(self.load_kg)?,
            Reps::new(self.reps)?,
            EpochMillis::entered(self.completed_at)?,
        );

        match self.number {
            Some(number) => Ok(set.with_number(SetNumber::new(number)?)),
            None => Ok(set),
        }
    }

    pub fn history_movement(&self) -> Result<Option<HistoryMovement>, Box<dyn Error>> {
        let Some(shown) = &self.shown else {
            return Ok(None);
        };
        let equipment = Equipment::all().into_iter().find(|known| known.name() == shown.equipment);

        Ok(Some(HistoryMovement::frozen(
            MovementId::new(&self.movement)?,
            Name::new(&shown.name),
            equipment.ok_or("the service knows no such equipment")?,
            LoadsMoved::frozen(LoadCount::new(shown.loads)?),
        )))
    }
}

// Every share link of a gym in the C++ server's terms, one that ended or expired too: by its account, then by its id.
#[derive(Default, PartialEq)]
pub struct SourceLinks {
    workouts: BTreeMap<(AccountId, String), SourceWorkoutLink>,
    logs: BTreeMap<(AccountId, String), SourceLogLink>,
}

impl SourceLinks {
    pub fn new() -> SourceLinks {
        SourceLinks::default()
    }

    // From that server's own tables; an absent equipment is a barbell there, and dumbbells are a pair unless one is told.
    pub async fn read(connection: &mut PgConnection) -> Result<SourceLinks, CopyError> {
        let set_rows = sqlx::query(
            "select share_id, frozen.id as workout, line ->> 'id' as id, line ->> 'exerciseId' as movement,
                 (line ->> 'setNumber')::bigint as number, (line ->> 'weightKg')::float8 as load_kg,
                 (line ->> 'reps')::bigint as reps, (line ->> 'completedAt')::bigint as completed_at,
                 line ->> 'exercise' as name, coalesce(line ->> 'equipment', 'barbell') as equipment,
                 case when line ->> 'equipment' = 'dumbbell' and coalesce(line ->> 'loadCount', '0') <> '1'
                      then 2::bigint else 1::bigint end as loads
             from gym_log_share_sessions frozen, jsonb_array_elements(frozen.workout -> 'sets') line",
        );
        let mut sets: BTreeMap<(String, String), BTreeMap<String, SourceSet>> = BTreeMap::new();
        for row in &set_rows.fetch_all(&mut *connection).await? {
            let workout = (row.try_get("share_id")?, row.try_get("workout")?);
            sets.entry(workout).or_default().insert(row.try_get("id")?, SourceSet::read(row)?);
        }

        let workout_rows = sqlx::query(
            "select share_id, id, (workout ->> 'startedAt')::bigint as started_at,
                 (workout ->> 'finishedAt')::bigint as finished_at,
                 nullif(workout ->> 'routineId', '') as routine, nullif(workout ->> 'routineName', '') as name
             from gym_log_share_sessions",
        );
        let mut workouts: BTreeMap<String, BTreeMap<String, SourceWorkout>> = BTreeMap::new();
        for row in &workout_rows.fetch_all(&mut *connection).await? {
            let id: (String, String) = (row.try_get("share_id")?, row.try_get("id")?);
            let workout = SourceWorkout::read(row, sets.remove(&id).unwrap_or_default())?;
            workouts.entry(id.0).or_default().insert(id.1, workout);
        }

        let mut links = SourceLinks::new();
        let log_rows = sqlx::query(
            "select user_id::text as owner, id, token, mode, scope = 'range' as is_range, from_ms, until_ms,
                 created_ms, expires_ms, revoked_ms is not null as is_revoked
             from gym_log_shares",
        );
        for row in &log_rows.fetch_all(&mut *connection).await? {
            let id: String = row.try_get("id")?;
            let link = SourceLogLink::read(row, workouts.remove(&id).unwrap_or_default())?;
            links.logs.insert((SourceLinks::owner(row)?, id), link);
        }

        let link_rows = sqlx::query(
            "select user_id::text as owner, session_id as id, token,
                 (extract(epoch from expires_at) * 1000)::bigint as expires_at
             from gym_session_shares",
        );
        for row in &link_rows.fetch_all(&mut *connection).await? {
            let link = SourceWorkoutLink::read(row)?;
            links.workouts.insert((SourceLinks::owner(row)?, row.try_get("id")?), link);
        }

        Ok(links)
    }

    pub fn owner(row: &PgRow) -> Result<AccountId, CopyError> {
        let owner: String = row.try_get("owner")?;
        AccountId::new(&owner).map_err(|_| CopyError::UnreadHead {
            key: owner.into(),
            column: "id",
        })
    }

    // A token whoever was sent the link can still open it by.
    pub fn opening_token(token: &ShareToken) -> Result<ShareToken, &'static str> {
        ShareToken::sent(token.as_str()).ok_or("no link of the service's opens by such a token")
    }

    pub fn add_workout(&mut self, account: &AccountId, share: &WorkoutShare) {
        let workout = share.workout().as_str().to_owned();
        self.workouts.insert((account.clone(), workout), SourceWorkoutLink::from(share));
    }

    pub fn add_log(&mut self, account: &AccountId, share: &LogShare, frozen: &[HistoryWorkout]) {
        let id = share.id().as_str().to_owned();
        self.logs.insert((account.clone(), id), SourceLogLink::new(share, frozen));
    }

    pub fn owners(&self) -> BTreeSet<&AccountId> {
        let workouts = self.workouts.keys().map(|(account, _)| account);
        workouts.chain(self.logs.keys().map(|(account, _)| account)).collect()
    }

    pub fn workout_count(&self) -> usize {
        self.workouts.len()
    }

    pub fn log_count(&self) -> usize {
        self.logs.len()
    }

    pub fn frozen_count(&self) -> usize {
        self.logs.values().map(|link| link.frozen.len()).sum()
    }

    // Each link these and the written ones do not hold alike.
    pub fn find_differences(&self, written: &SourceLinks) -> Vec<Finding> {
        let workouts: BTreeSet<_> = self.workouts.keys().chain(written.workouts.keys()).collect();
        let workouts = workouts
            .into_iter()
            .filter(|key| self.workouts.get(key) != written.workouts.get(key))
            .map(|(account, workout)| (account, "workout link", workout));

        let logs: BTreeSet<_> = self.logs.keys().chain(written.logs.keys()).collect();
        let logs = logs
            .into_iter()
            .filter(|key| self.logs.get(key) != written.logs.get(key))
            .map(|(account, id)| (account, "log link", id));

        let rule = "is not written as the source holds it";
        workouts
            .chain(logs)
            .map(|(account, kind, id)| Finding::link(account, kind, id, rule))
            .collect()
    }
}

// The links as the service keeps them, each beside its account.
pub struct GymLinks {
    workouts: Vec<(AccountId, WorkoutShare)>,
    logs: Vec<(AccountId, LogShare, Vec<HistoryWorkout>)>,
}

impl GymLinks {
    // Every link of the source, or each one the service does not take.
    pub fn new(source: &SourceLinks) -> Result<GymLinks, CopyError> {
        let mut findings = Vec::new();

        let mut workouts = Vec::new();
        for ((account, workout), link) in &source.workouts {
            match link.share(workout) {
                Ok(share) => workouts.push((account.clone(), share)),
                Err(rule) => {
                    let rule = rule.to_string();
                    findings.push(Finding::link(account, "workout link", workout, &rule));
                }
            }
        }

        let mut logs = Vec::new();
        for ((account, id), link) in &source.logs {
            let taken = link.share(id).and_then(|share| Ok((share, link.frozen_workouts()?)));
            match taken {
                Ok((share, frozen)) => logs.push((account.clone(), share, frozen)),
                Err(rule) => {
                    findings.push(Finding::link(account, "log link", id, &rule.to_string()));
                }
            }
        }

        if !findings.is_empty() {
            return Err(CopyError::Unmapped(findings));
        }
        Ok(GymLinks { workouts, logs })
    }

    pub fn workouts(&self) -> &[(AccountId, WorkoutShare)] {
        &self.workouts
    }

    pub fn logs(&self) -> &[(AccountId, LogShare, Vec<HistoryWorkout>)] {
        &self.logs
    }
}
