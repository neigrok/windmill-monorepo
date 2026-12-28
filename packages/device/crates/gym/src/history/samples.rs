use std::path::Path;

use device_kit::zone::{Zone, ZoneTables};
use product_gym::body::{BodyWeight, WeighIn};
use product_gym::ids::{MovementId, SetId, WorkoutId};
use product_gym::plan::{Plan, PlanEntry};
use product_gym::time::{Day, EpochMillis};
use product_gym::values::{HeldLoad, Reps};
use product_gym::workout::{Finish, LoggedSet, NotedSet, NotedWorkout, Workout};

use crate::catalogue::{Catalogue, FormerNames};
use crate::history::logbook::Logbook;
use crate::history::past::History;
use crate::history::weigh_ins::WeighIns;
use crate::seeds::SeedList;

// A log as a test tells it, in Berlin.
pub struct SampleLog {
    workouts: Vec<NotedWorkout>,
    weigh_ins: Vec<WeighIn>,
    is_whole: bool,
}

impl SampleLog {
    pub fn new() -> SampleLog {
        SampleLog {
            workouts: Vec::new(),
            weigh_ins: Vec::new(),
            is_whole: true,
        }
    }

    pub fn catalogue() -> Catalogue {
        let former_names = FormerNames::new(None);
        Catalogue::new(&SeedList::seeds(), vec![], vec![], &former_names)
    }

    // An instant by its text, like 2027-01-15T18:00:00Z.
    pub fn at(text: &str) -> EpochMillis {
        let midnight = Day::new(&text[..10]).unwrap();
        let days =
            (0..40_000_u64).find(|days| Day::utc(EpochMillis::new(days * 86_400_000)) == midnight);
        let part = |from: usize| text[from..from + 2].parse::<u64>().unwrap();
        let seconds = part(11) * 3_600 + part(14) * 60 + part(17);
        EpochMillis::new(days.unwrap() * 86_400_000 + seconds * 1_000)
    }

    // By the instant it began, which is its id too, how many minutes it took, and its sets: the movement, the load and the reps.
    pub fn with_workout(self, start: &str, minutes: u64, sets: &[(&str, f64, i64)]) -> SampleLog {
        self.with(start, minutes, None, sets)
    }

    pub fn with_planned(
        self,
        start: &str,
        lines: Vec<PlanEntry>,
        sets: &[(&str, f64, i64)],
    ) -> SampleLog {
        self.with(
            start,
            60,
            Some(Plan::new("Big day".to_owned(), lines)),
            sets,
        )
    }

    fn with(
        mut self,
        start: &str,
        minutes: u64,
        plan: Option<Plan>,
        sets: &[(&str, f64, i64)],
    ) -> SampleLog {
        let id = WorkoutId::new(&start[..19].replace([':', '-'], "")).unwrap();
        let started_at = SampleLog::at(start);
        let finish = EpochMillis::new(started_at.millis() + minutes * 60_000);
        let workout = Workout::new(id.clone(), started_at).with_finish(Finish::new(finish, None));
        let workout = match plan {
            Some(plan) => workout.with_plan(plan),
            None => workout,
        };

        let sets = sets.iter().enumerate().map(|(place, (movement, kg, reps))| {
            let set = LoggedSet::new(
                SetId::new(&format!("{}-{place:02}", id.as_str())).unwrap(),
                id.clone(),
                MovementId::new(movement).unwrap(),
                HeldLoad::new(*kg).unwrap(),
                Reps::new(*reps).unwrap(),
                EpochMillis::new(started_at.millis() + place as u64 * 1_000),
            );
            NotedSet::new(set, String::new())
        });
        self.workouts.push(NotedWorkout::new(workout, sets.collect()));
        self
    }

    pub fn with_weigh_in(mut self, day: &str, kg: f64, recorded_at: &str) -> SampleLog {
        let weight = BodyWeight::new(kg).unwrap();
        let recorded_at = SampleLog::at(recorded_at);
        self.weigh_ins.push(WeighIn::new(Day::new(day).unwrap(), weight, recorded_at));
        self
    }

    // As a phone holds it while the rest is still to come.
    pub fn cut_short(self) -> SampleLog {
        SampleLog {
            is_whole: false,
            ..self
        }
    }

    pub fn logbook(&self, now: &str) -> Logbook {
        let weigh_ins = WeighIns::new(self.weigh_ins.clone());
        Logbook::new(
            self.workouts.clone().into(),
            weigh_ins,
            SampleLog::at(now),
            self.is_whole,
        )
    }

    pub fn zone() -> Zone {
        let tables = ZoneTables::open(Path::new("/usr/share/zoneinfo")).unwrap();
        tables.zone("Europe/Berlin").unwrap()
    }

    pub fn history(&self, now: &str) -> History {
        History::new(
            &self.logbook(now),
            &SampleLog::catalogue(),
            SampleLog::zone(),
        )
        .unwrap()
    }
}
