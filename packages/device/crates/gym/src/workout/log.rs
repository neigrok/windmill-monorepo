use std::collections::BTreeMap;

use product_gym::ids::{SetId, WorkoutId};
use product_gym::plan::Plan;
use product_gym::time::EpochMillis;
use product_gym::values::Revision;
use product_gym::workout::{LoggedWorkout, NotedSet, NotedWorkout, Workout};

use crate::errors::Unreadable;
use crate::records::{GymScope, GymView, HeldGym, StoredRecord};
use crate::workout::held_workout::HeldWorkout;

// A workout as its record holds it. A plan that nobody can read keeps no one from logging into it, ending it or deleting it.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredWorkout {
    workout: Workout,
    plan_fault: Option<Unreadable>,
    // The revision its routine had as it began, where the log said one.
    started_from: Option<Revision>,
}

impl StoredWorkout {
    pub fn new(workout: Workout, started_from: Option<Revision>) -> StoredWorkout {
        StoredWorkout {
            workout,
            plan_fault: None,
            started_from,
        }
    }

    pub fn with_plan_fault(self, plan_fault: Unreadable) -> StoredWorkout {
        StoredWorkout {
            plan_fault: Some(plan_fault),
            ..self
        }
    }

    pub fn workout(&self) -> &Workout {
        &self.workout
    }

    pub fn started_from(&self) -> Option<Revision> {
        self.started_from
    }

    // None where it follows none.
    pub fn plan(&self) -> Result<Option<&Plan>, Unreadable> {
        match self.plan_fault {
            Some(fault) => Err(fault),
            None => Ok(self.workout.plan()),
        }
    }
}

// Every workout that one view of the store shows, and its sets beside it, so nothing asked of one workout looks through them all.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutLog {
    workouts: Vec<StoredWorkout>,
    sets: BTreeMap<WorkoutId, Vec<NotedSet>>,
}

impl WorkoutLog {
    pub fn new(workouts: Vec<StoredWorkout>, sets: Vec<NotedSet>) -> WorkoutLog {
        let mut by_workout: BTreeMap<WorkoutId, Vec<NotedSet>> = BTreeMap::new();
        for noted in sets {
            by_workout.entry(noted.set().workout().clone()).or_default().push(noted);
        }

        WorkoutLog {
            workouts,
            sets: by_workout,
        }
    }

    pub fn shown(view: &GymView) -> Result<WorkoutLog, Unreadable> {
        let workouts = view.records(GymScope::WORKOUT, StoredRecord::workout)?;
        let sets = view.records(GymScope::SET, StoredRecord::noted_set)?;

        Ok(WorkoutLog::new(workouts, sets))
    }

    pub fn find(&self, id: &WorkoutId) -> Option<&StoredWorkout> {
        self.workouts.iter().find(|stored| stored.workout.id() == id)
    }

    pub fn find_set(&self, id: &SetId) -> Option<&NotedSet> {
        self.sets.values().flatten().find(|noted| noted.set().id() == id)
    }

    pub fn sets(&self, id: &WorkoutId) -> &[NotedSet] {
        self.sets.get(id).map(Vec::as_slice).unwrap_or_default()
    }

    // A workout of either view with the sets this one shows of it.
    pub fn logged(&self, workout: &Workout) -> LoggedWorkout {
        let own = self.sets(workout.id()).iter().map(NotedSet::set).cloned();

        LoggedWorkout::new(workout.clone(), own.collect())
    }

    pub fn noted(&self, workout: &Workout) -> NotedWorkout {
        NotedWorkout::new(workout.clone(), self.sets(workout.id()).to_vec())
    }
}

// The whole log as the phone holds it at one moment: as it is drawn, and as it stands without what may still be undone.
#[derive(Clone, Debug)]
pub struct HeldLog {
    drawn: WorkoutLog,
    // None while nothing can be undone, for then the two are the same.
    stored: Option<WorkoutLog>,
    now: EpochMillis,
}

impl HeldLog {
    pub fn new(drawn: WorkoutLog, stored: Option<WorkoutLog>, now: EpochMillis) -> HeldLog {
        HeldLog { drawn, stored, now }
    }

    pub fn shown(gym: &HeldGym, now: EpochMillis) -> Result<HeldLog, Unreadable> {
        let drawn = WorkoutLog::shown(gym.drawn())?;
        let stored = gym.undone().map(WorkoutLog::shown).transpose()?;

        Ok(HeldLog { drawn, stored, now })
    }

    pub fn now(&self) -> EpochMillis {
        self.now
    }

    pub fn drawn(&self) -> &WorkoutLog {
        &self.drawn
    }

    pub fn stored(&self) -> &WorkoutLog {
        self.stored.as_ref().unwrap_or(&self.drawn)
    }

    // One of it, as an act on it is held to it. None where it is not drawn: it is gone, whatever may still be undone.
    pub fn workout(&self, id: &WorkoutId) -> Option<HeldWorkout> {
        let drawn = self.drawn.find(id)?.clone();
        let held = HeldWorkout::new(drawn, self.drawn.sets(id).to_vec(), self.now);

        Some(match &self.stored {
            Some(stored) => held.with_stored(stored.find(id).cloned(), stored.sets(id).to_vec()),
            None => held,
        })
    }

    // The workout a person is in.
    pub fn open(&self) -> Option<HeldWorkout> {
        let unfinished = self.drawn.workouts.iter().filter(|held| held.workout.is_open());
        let unfinished = unfinished.filter_map(|held| self.workout(held.workout.id()));

        HeldWorkout::open_among(unfinished.collect())
    }

    // Every workout that is drawn, one that nobody finished in time with the finish the product gives it.
    pub fn workouts(&self) -> Vec<NotedWorkout> {
        let drawn = self.drawn.workouts.iter();

        drawn.map(|held| self.drawn.noted(&self.closed(&held.workout))).collect()
    }

    // The same out of a log that nothing more is asked of, so its sets are not copied.
    pub fn into_workouts(mut self) -> Vec<NotedWorkout> {
        let drawn = self.drawn.workouts.iter();
        let closed: Vec<Workout> = drawn.map(|held| self.closed(&held.workout)).collect();

        let noted = closed.into_iter().map(|workout| {
            let sets = self.drawn.sets.remove(workout.id()).unwrap_or_default();
            NotedWorkout::new(workout, sets)
        });
        noted.collect()
    }

    pub fn closed(&self, workout: &Workout) -> Workout {
        // One that somebody finished keeps its finish, whatever its sets say.
        if !workout.is_open() {
            return workout.clone();
        }

        match self.stored().logged(workout).stale_finish(self.now) {
            Some(finish) => workout.clone().with_finish(finish),
            None => workout.clone(),
        }
    }
}
