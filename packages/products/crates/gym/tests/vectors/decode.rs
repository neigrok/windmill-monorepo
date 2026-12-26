use std::fs;
use std::path::Path;

use product_gym::ids::{MovementId, RoutineId, SetId, WorkoutId};
use product_gym::movement::{
    Aliases, Equipment, LoadCount, Movement, MovementOverride, Movements, OwnMovement, Pattern,
    SeedMovement, Seeds, Step,
};
use product_gym::plan::{Plan, PlanEntry, SetTarget, Targets};
use product_gym::reads::estimate::Estimate;
use product_gym::reads::history::{History, HistoryFilter, HistoryWorkout, PageCursor, PageLimit};
use product_gym::routine::Routine;
use product_gym::time::{EpochMillis, Period, Zone};
use product_gym::values::{HeldLoad, Name, Reps, RestSeconds, SetNumber, TargetReps};
use product_gym::workout::{
    ClosedBy, Finish, LoggedSet, LoggedWorkout, NotedSet, NotedWorkout, Workout,
};
use serde_json::Value;

pub fn estimate(fact: &Value) -> Option<Estimate> {
    let load = HeldLoad::new(fact["weightKg"].as_f64().unwrap()).unwrap();
    let reps = Reps::new(fact["reps"].as_i64().unwrap()).unwrap();
    Estimate::new(load, reps)
}

pub fn instant(value: &Value) -> EpochMillis {
    EpochMillis::new(value.as_u64().unwrap())
}

pub fn movement_id(id: &str) -> MovementId {
    MovementId::new(id).unwrap()
}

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
    pub fn new(records: &Value) -> Log {
        let rows: Vec<Row> = records["drawn"].as_array().unwrap().iter().map(Row).collect();
        let of_type = |name: &'static str| rows.iter().filter(move |row| row.0["t"] == name);

        let sets: Vec<NotedSet> = of_type("set").map(Row::set).collect();
        let noted_workouts: Vec<NotedWorkout> =
            of_type("session").map(|row| NotedWorkout::new(row.workout(), sets.clone())).collect();
        Log {
            seeds: seeds(),
            own: of_type("exercise").map(Row::own_movement).collect(),
            overrides: of_type("exerciseName").map(Row::movement_override).collect(),
            routines: of_type("routine").map(Row::routine).collect(),
            workouts: noted_workouts.iter().map(NotedWorkout::logged).collect(),
            noted_workouts,
        }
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

    pub fn noted_set(&self, set: &LoggedSet) -> &NotedSet {
        let mut sets = self.noted_workouts.iter().flat_map(NotedWorkout::sets);
        sets.find(|noted| noted.set() == set).unwrap()
    }

    pub fn workout(&self, id: &str) -> &LoggedWorkout {
        self.workouts.iter().find(|workout| workout.id().as_str() == id).unwrap()
    }

    pub fn movement(&self, id: &str) -> Movement {
        self.movements().find(&movement_id(id)).unwrap()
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

// What a case asks of the history.
pub struct HistoryAsk {
    filter: HistoryFilter,
    cursor: Option<PageCursor>,
    limit: PageLimit,
}

impl HistoryAsk {
    pub fn new(asked: &Value) -> HistoryAsk {
        let mut filter = HistoryFilter::new(Period::WHOLE);
        if let Some(movement) = asked["exercise"].as_str() {
            filter = filter.with_movement(movement_id(movement));
        }
        if let Some(routine) = asked["routine"].as_str() {
            filter = filter.with_routine(RoutineId::new(routine).unwrap());
        }

        let last = asked["beforeId"].as_str().map(|id| WorkoutId::new(id).unwrap());
        let before = asked["before"].as_u64().map(EpochMillis::new);
        let limit = asked["limit"].as_u64();
        HistoryAsk {
            filter,
            cursor: before.map(|at| PageCursor::new(at, last).unwrap()),
            limit: limit.map_or(PageLimit::DEFAULT, |limit| {
                PageLimit::new(limit as usize).unwrap()
            }),
        }
    }

    pub fn filter(&self) -> &HistoryFilter {
        &self.filter
    }

    pub fn cursor(&self) -> Option<&PageCursor> {
        self.cursor.as_ref()
    }

    pub fn limit(&self) -> PageLimit {
        self.limit
    }
}

// The calendar every case is read by.
pub struct Utc;

impl Zone for Utc {
    fn offset_seconds(&self, _at: EpochMillis) -> i32 {
        0
    }
}

// The movements the app brings, as the door reads them.
fn seeds() -> Seeds {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../api-contract/gym/movements.json");
    let listed: Vec<Value> = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();

    let seeds = listed.iter().map(|seed| {
        let text = |member: &str| seed[member].as_str().unwrap();
        SeedMovement::new(
            movement_id(text("id")),
            Name::new(text("name")),
            pattern(text("pattern")),
            equipment(text("equipment")),
            Step::new(seed["stepKg"].as_f64().unwrap()).unwrap(),
            seed["loadCount"].as_i64().map(|count| LoadCount::new(count).unwrap()),
        )
    });
    Seeds::new(seeds.collect())
}

fn pattern(name: &str) -> Pattern {
    Pattern::all().into_iter().find(|held| held.name() == name).unwrap()
}

fn equipment(name: &str) -> Equipment {
    Equipment::all().into_iter().find(|held| held.name() == name).unwrap()
}

// A drawn row: its type, its id, and the value and stamp of each register.
struct Row<'a>(&'a Value);

impl Row<'_> {
    fn id(&self) -> &str {
        self.0["id"].as_str().unwrap()
    }

    fn field(&self, register: &str) -> Option<&Value> {
        self.0["f"].get(register).map(|written| &written[0]).filter(|value| !value.is_null())
    }

    fn text(&self, register: &str) -> Option<&str> {
        self.field(register).map(|value| value.as_str().unwrap())
    }

    fn set(&self) -> NotedSet {
        // Three cases name a set by fewer letters than a minted id has, and none of them answers with it.
        let set = LoggedSet::new(
            SetId::new(&format!("{:0<8}", self.id())).unwrap(),
            WorkoutId::new(self.text("sessionId").unwrap()).unwrap(),
            movement_id(self.text("exerciseId").unwrap()),
            HeldLoad::new(self.field("weightKg").unwrap().as_f64().unwrap()).unwrap(),
            Reps::new(self.field("reps").unwrap().as_i64().unwrap()).unwrap(),
            instant(self.field("completedAt").unwrap()),
        );

        let noted = NotedSet::new(set, self.text("note").unwrap_or_default().to_owned());
        match self.0["v"]["setNumber"].as_i64() {
            Some(number) => noted.with_number(SetNumber::new(number).unwrap()),
            None => noted,
        }
    }

    fn workout(&self) -> Workout {
        let started_at = instant(self.field("startedAt").unwrap());
        let mut workout = Workout::new(WorkoutId::new(self.id()).unwrap(), started_at)
            .with_routine(
                self.routine_id("routineId"),
                self.routine_id("historyRoutineId"),
            )
            .with_display_name(self.text("displayName").map(str::to_owned));

        if let Some(plan) = self.field("plan") {
            let routine_name = plan["routine"].as_str().unwrap().to_owned();
            workout = workout.with_plan(Plan::new(routine_name, entries(&plan["entries"])));
        }
        if let Some(finished_at) = self.field("finishedAt") {
            let closed_by = self.text("closedBy").map(|name| {
                ClosedBy::all().into_iter().find(|closed_by| closed_by.name() == name).unwrap()
            });
            workout = workout.with_finish(Finish::new(instant(finished_at), closed_by));
        }
        workout
    }

    fn routine_id(&self, register: &str) -> Option<RoutineId> {
        self.text(register).map(|id| RoutineId::new(id).unwrap())
    }

    fn routine(&self) -> Routine {
        let position = self.field("position").unwrap().as_u64().unwrap();
        Routine::new(
            RoutineId::new(self.id()).unwrap(),
            Name::new(self.text("name").unwrap()),
            entries(self.field("entries").unwrap()),
        )
        .with_position(u32::try_from(position).unwrap())
    }

    fn own_movement(&self) -> OwnMovement {
        OwnMovement::new(
            movement_id(self.id()),
            Name::new(self.text("name").unwrap()),
            pattern(self.text("pattern").unwrap()),
            self.equipment().unwrap(),
            Step::new(self.field("stepKg").unwrap().as_f64().unwrap()).unwrap(),
            self.aliases(),
        )
    }

    fn movement_override(&self) -> MovementOverride {
        let load_count =
            self.field("loadCount").map(|count| LoadCount::new(count.as_i64().unwrap()).unwrap());
        MovementOverride::new(
            movement_id(self.id()),
            self.text("name").map(Name::new),
            self.equipment(),
            load_count,
            self.aliases(),
        )
    }

    fn equipment(&self) -> Option<Equipment> {
        self.text("equipment").map(equipment)
    }

    fn aliases(&self) -> Aliases {
        let names = self.field("aliases").and_then(Value::as_array);
        Aliases::new(
            names.into_iter().flatten().map(|name| Name::new(name.as_str().unwrap())).collect(),
        )
    }
}

fn entries(lines: &Value) -> Vec<PlanEntry> {
    lines
        .as_array()
        .unwrap()
        .iter()
        .map(|line| {
            let sets = line.get("sets").and_then(Value::as_array).map(|sets| {
                sets.iter()
                    .map(|set| {
                        SetTarget::new(
                            set["reps"].as_i64().map(|reps| TargetReps::new(reps).unwrap()),
                            set["weightKg"].as_f64().map(|kg| HeldLoad::new(kg).unwrap()),
                        )
                    })
                    .collect()
            });
            let rest = line["restSeconds"].as_i64().map(|rest| RestSeconds::new(rest).unwrap());

            let movement = movement_id(line["exerciseId"].as_str().unwrap());
            PlanEntry::new(movement, Targets::new(sets, rest))
        })
        .collect()
}
