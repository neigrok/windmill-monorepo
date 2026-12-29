use std::collections::BTreeMap;

use product_gym::errors::RecordRef;
use product_gym::ids::{SetId, WorkoutId};
use product_gym::plan::Plan;
use product_gym::time::EpochMillis;
use product_gym::values::Revision;
use product_gym::workout::{LoggedSet, LoggedWorkout, NotedSet, NotedWorkout, Workout};

use crate::errors::{Refused, Unreadable};
use crate::records::{GymScope, GymView, HeldGym, StoredRecord};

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

    fn with_workout(mut self, noted: &NotedWorkout) -> WorkoutLog {
        self.workouts.push(StoredWorkout::new(noted.workout().clone(), None));
        self.sets.insert(noted.id().clone(), noted.sets().to_vec());
        self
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

// The log as the phone holds it at one moment: as it is drawn, and as it stands without what may still be undone.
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

    // As if a workout that is held elsewhere stood in it.
    pub fn with_workout(self, noted: &NotedWorkout) -> HeldLog {
        let stored = self.stored().clone().with_workout(noted);

        HeldLog {
            drawn: self.drawn.with_workout(noted),
            stored: Some(stored),
            now: self.now,
        }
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

    // The workout a person is in. A set they just deleted keeps it open until the deletion lands, as it does for the account.
    pub fn open(&self) -> Option<&StoredWorkout> {
        let open = self.drawn.workouts.iter();
        let open = open.filter(|held| !self.stored().logged(&held.workout).is_closed(self.now));

        open.max_by(|left, right| left.workout.compare_start(&right.workout))
    }

    // Every workout that is drawn, one that nobody finished in time with the finish the product gives it.
    pub fn workouts(&self) -> Vec<NotedWorkout> {
        let drawn = self.drawn.workouts.iter();

        drawn.map(|held| self.drawn.noted(&self.closed(&held.workout))).collect()
    }

    pub fn closed(&self, workout: &Workout) -> Workout {
        match self.stored().logged(workout).stale_finish(self.now) {
            Some(finish) => workout.clone().with_finish(finish),
            None => workout.clone(),
        }
    }

    // What an act on a workout is held to. One that is not drawn is gone, whatever may still be undone.
    pub fn standing(&self, id: &WorkoutId) -> Result<&StoredWorkout, Refused> {
        let Some(drawn) = self.drawn.find(id) else {
            return Err(Refused::Gone(RecordRef::Workout(id.clone())));
        };

        Ok(self.stored().find(id).unwrap_or(drawn))
    }

    // The sets either view shows of a workout: one that was just deleted counts until its deletion lands.
    pub fn sets(&self, id: &WorkoutId) -> impl Iterator<Item = &LoggedSet> {
        let drawn = self.drawn.sets(id);
        let stored = self.stored.iter().flat_map(|stored| stored.sets(id));

        drawn.iter().chain(stored).map(NotedSet::set)
    }
}
