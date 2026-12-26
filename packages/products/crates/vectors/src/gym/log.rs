use product_gym::ids::{MovementId, RoutineId, SetId, WorkoutId};
use product_gym::movement::{
    Aliases, Equipment, LoadCount, Movement, MovementOverride, Movements, OwnMovement, Pattern,
    SeedMovement, Seeds, Step,
};
use product_gym::plan::{Plan, PlanEntry, SetTarget, Targets};
use product_gym::reads::history::{History, HistoryFilter, HistoryWorkout};
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Name, Reps, RestSeconds, SetNumber, TargetReps};
use product_gym::workout::{
    ClosedBy, Finish, LoggedSet, LoggedWorkout, NotedSet, NotedWorkout, Workout,
};
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::errors::CaseError;

// The records a case draws, as the server holds them.
pub struct Log {
    seeds: Seeds,
    own: Vec<OwnMovement>,
    overrides: Vec<MovementOverride>,
    routines: Vec<Routine>,
    workouts: Vec<LoggedWorkout>,
    noted_workouts: Vec<NotedWorkout>,
}

impl Log {
    pub fn new(records: DrawnRecords) -> Result<Log, CaseError> {
        let mut own = Vec::new();
        let mut overrides = Vec::new();
        let mut routines = Vec::new();
        let mut workouts = Vec::new();
        let mut sets = Vec::new();
        for row in records.drawn {
            match row {
                DrawnRow::Exercise(row) => own.push(row.movement()?),
                DrawnRow::ExerciseName(row) => overrides.push(row.movement_override()?),
                DrawnRow::Routine(row) => routines.push(row.routine()?),
                DrawnRow::Session(row) => workouts.push(row.workout()?),
                DrawnRow::Set(row) => sets.push(row.set()?),
                DrawnRow::Unread => {}
            }
        }

        let noted_workouts: Vec<NotedWorkout> =
            workouts.into_iter().map(|own| NotedWorkout::new(own, sets.clone())).collect();
        Ok(Log {
            seeds: SeedRow::all()?,
            own,
            overrides,
            routines,
            workouts: noted_workouts.iter().map(NotedWorkout::logged).collect(),
            noted_workouts,
        })
    }

    pub fn routines(&self) -> &[Routine] {
        &self.routines
    }

    pub fn workouts(&self) -> &[LoggedWorkout] {
        &self.workouts
    }

    pub fn noted_workouts(&self) -> &[NotedWorkout] {
        &self.noted_workouts
    }

    pub fn noted_set(&self, set: &LoggedSet) -> Option<&NotedSet> {
        self.noted_workouts.iter().flat_map(NotedWorkout::sets).find(|noted| noted.set() == set)
    }

    pub fn workout(&self, id: &str) -> Result<&LoggedWorkout, CaseError> {
        self.workouts.iter().find(|workout| workout.id().as_str() == id).ok_or_else(|| {
            CaseError::Unknown {
                what: "workout",
                name: id.to_owned(),
            }
        })
    }

    pub fn movement(&self, id: &str) -> Result<Movement, CaseError> {
        self.movements().find(&MovementId::new(id)?).ok_or_else(|| CaseError::Unknown {
            what: "movement",
            name: id.to_owned(),
        })
    }

    pub fn movements(&self) -> Movements<'_> {
        Movements::new(&self.seeds, self.own.clone(), self.overrides.clone())
    }

    pub fn history(&self, filter: &HistoryFilter) -> History {
        let movements = self.movements();
        let workouts = self.workouts.iter().cloned();
        let read = workouts.map(|workout| HistoryWorkout::new(workout, &movements));

        History::new(read.collect(), filter)
    }
}

#[derive(Deserialize)]
pub struct DrawnRecords {
    drawn: Vec<DrawnRow>,
}

// A row of the engine's, by its type, with the registers a read of the server's looks at.
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "camelCase")]
enum DrawnRow {
    Exercise(ExerciseRow),
    ExerciseName(ExerciseNameRow),
    Routine(RoutineRow),
    Session(SessionRow),
    Set(SetRow),
    #[serde(other)]
    Unread,
}

// A register as a row writes it: its value, then its stamp.
#[derive(Deserialize)]
struct Register<T>(T, IgnoredAny);

#[derive(Deserialize)]
struct ExerciseRow {
    id: String,
    f: ExerciseRegisters,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExerciseRegisters {
    name: Register<String>,
    pattern: Register<String>,
    equipment: Register<String>,
    step_kg: Register<f64>,
    aliases: Option<Register<Vec<String>>>,
}

impl ExerciseRow {
    fn movement(self) -> Result<OwnMovement, CaseError> {
        Ok(OwnMovement::new(
            MovementId::new(&self.id)?,
            Name::new(&self.f.name.0),
            SeedRow::pattern(&self.f.pattern.0)?,
            SeedRow::equipment(&self.f.equipment.0)?,
            Step::new(self.f.step_kg.0)?,
            Register::aliases(self.f.aliases),
        ))
    }
}

#[derive(Deserialize)]
struct ExerciseNameRow {
    id: String,
    f: ExerciseNameRegisters,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExerciseNameRegisters {
    name: Option<Register<String>>,
    equipment: Option<Register<String>>,
    load_count: Option<Register<i64>>,
    aliases: Option<Register<Vec<String>>>,
}

impl ExerciseNameRow {
    fn movement_override(self) -> Result<MovementOverride, CaseError> {
        let equipment =
            self.f.equipment.map(|equipment| SeedRow::equipment(&equipment.0)).transpose()?;
        let load_count = self.f.load_count.map(|count| LoadCount::new(count.0)).transpose()?;

        Ok(MovementOverride::new(
            MovementId::new(&self.id)?,
            self.f.name.map(|name| Name::new(&name.0)),
            equipment,
            load_count,
            Register::aliases(self.f.aliases),
        ))
    }
}

impl Register<Vec<String>> {
    fn aliases(written: Option<Register<Vec<String>>>) -> Aliases {
        let names = written.map(|names| names.0).unwrap_or_default();
        Aliases::new(names.iter().map(|name| Name::new(name)).collect())
    }
}

#[derive(Deserialize)]
struct RoutineRow {
    id: String,
    f: RoutineRegisters,
}

#[derive(Deserialize)]
struct RoutineRegisters {
    name: Register<String>,
    position: Register<u32>,
    entries: Register<Vec<EntryLine>>,
}

impl RoutineRow {
    fn routine(self) -> Result<Routine, CaseError> {
        let routine = Routine::new(
            RoutineId::new(&self.id)?,
            Name::new(&self.f.name.0),
            EntryLine::entries(self.f.entries.0)?,
        );

        Ok(routine.with_position(self.f.position.0))
    }
}

#[derive(Deserialize)]
struct SessionRow {
    id: String,
    f: SessionRegisters,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionRegisters {
    started_at: Register<u64>,
    finished_at: Option<Register<u64>>,
    closed_by: Option<Register<String>>,
    routine_id: Option<Register<String>>,
    history_routine_id: Option<Register<String>>,
    display_name: Option<Register<String>>,
    plan: Option<Register<PlanLine>>,
}

#[derive(Deserialize)]
struct PlanLine {
    routine: String,
    entries: Vec<EntryLine>,
}

impl SessionRow {
    fn workout(self) -> Result<Workout, CaseError> {
        let routine = self.f.routine_id.map(|id| RoutineId::new(&id.0)).transpose()?;
        let history_routine =
            self.f.history_routine_id.map(|id| RoutineId::new(&id.0)).transpose()?;
        let started_at = EpochMillis::new(self.f.started_at.0);

        let mut workout = Workout::new(WorkoutId::new(&self.id)?, started_at)
            .with_routine(routine, history_routine)
            .with_display_name(self.f.display_name.map(|name| name.0));
        if let Some(Register(plan, _)) = self.f.plan {
            workout = workout.with_plan(Plan::new(plan.routine, EntryLine::entries(plan.entries)?));
        }
        if let Some(finished_at) = self.f.finished_at {
            let closed_by = match self.f.closed_by {
                Some(Register(name, _)) => Some(
                    ClosedBy::all().into_iter().find(|closed_by| closed_by.name() == name).ok_or(
                        CaseError::Unknown {
                            what: "way to close a workout",
                            name,
                        },
                    )?,
                ),
                None => None,
            };
            workout = workout.with_finish(Finish::new(EpochMillis::new(finished_at.0), closed_by));
        }

        Ok(workout)
    }
}

#[derive(Deserialize)]
struct SetRow {
    id: String,
    f: SetRegisters,
    #[serde(default)]
    v: SetAnnotations,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetRegisters {
    session_id: Register<String>,
    exercise_id: Register<String>,
    weight_kg: Register<f64>,
    reps: Register<i64>,
    completed_at: Register<u64>,
    note: Option<Register<String>>,
}

// What the server says of a set beside its registers.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetAnnotations {
    set_number: Option<i64>,
}

impl SetRow {
    fn set(self) -> Result<NotedSet, CaseError> {
        // Three cases name a set by fewer letters than a minted id has, and none of them answers with it.
        let set = LoggedSet::new(
            SetId::new(&format!("{:0<8}", self.id))?,
            WorkoutId::new(&self.f.session_id.0)?,
            MovementId::new(&self.f.exercise_id.0)?,
            HeldLoad::new(self.f.weight_kg.0)?,
            Reps::new(self.f.reps.0)?,
            EpochMillis::new(self.f.completed_at.0),
        );

        let noted = NotedSet::new(set, self.f.note.map(|note| note.0).unwrap_or_default());
        match self.v.set_number {
            Some(number) => Ok(noted.with_number(SetNumber::new(number)?)),
            None => Ok(noted),
        }
    }
}

// A line of a plan, a routine's and a frozen one's alike.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntryLine {
    exercise_id: String,
    sets: Option<Vec<TargetLine>>,
    rest_seconds: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TargetLine {
    reps: Option<i64>,
    weight_kg: Option<f64>,
}

impl EntryLine {
    fn entries(lines: Vec<EntryLine>) -> Result<Vec<PlanEntry>, CaseError> {
        lines.into_iter().map(EntryLine::entry).collect()
    }

    fn entry(self) -> Result<PlanEntry, CaseError> {
        let sets = match self.sets {
            Some(sets) => {
                Some(sets.into_iter().map(TargetLine::target).collect::<Result<Vec<_>, _>>()?)
            }
            None => None,
        };
        let rest = self.rest_seconds.map(RestSeconds::new).transpose()?;

        Ok(PlanEntry::new(
            MovementId::new(&self.exercise_id)?,
            Targets::new(sets, rest),
        ))
    }
}

impl TargetLine {
    fn target(self) -> Result<SetTarget, CaseError> {
        let reps = self.reps.map(TargetReps::new).transpose()?;
        let load = self.weight_kg.map(HeldLoad::new).transpose()?;
        Ok(SetTarget::new(reps, load))
    }
}

// A movement the app brings, as the contract lists it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeedRow {
    id: String,
    name: String,
    pattern: String,
    equipment: String,
    step_kg: f64,
    load_count: Option<i64>,
}

impl SeedRow {
    fn all() -> Result<Seeds, CaseError> {
        let listed: Vec<SeedRow> = serde_json::from_str(include_str!(
            "../../../../../api-contract/gym/movements.json"
        ))?;

        let seeds: Result<Vec<SeedMovement>, CaseError> =
            listed.into_iter().map(SeedRow::movement).collect();
        Ok(Seeds::new(seeds?))
    }

    fn movement(self) -> Result<SeedMovement, CaseError> {
        Ok(SeedMovement::new(
            MovementId::new(&self.id)?,
            Name::new(&self.name),
            SeedRow::pattern(&self.pattern)?,
            SeedRow::equipment(&self.equipment)?,
            Step::new(self.step_kg)?,
            self.load_count.map(LoadCount::new).transpose()?,
        ))
    }

    fn pattern(name: &str) -> Result<Pattern, CaseError> {
        Pattern::all().into_iter().find(|pattern| pattern.name() == name).ok_or_else(|| {
            CaseError::Unknown {
                what: "pattern",
                name: name.to_owned(),
            }
        })
    }

    fn equipment(name: &str) -> Result<Equipment, CaseError> {
        Equipment::all().into_iter().find(|equipment| equipment.name() == name).ok_or_else(|| {
            CaseError::Unknown {
                what: "equipment",
                name: name.to_owned(),
            }
        })
    }
}
