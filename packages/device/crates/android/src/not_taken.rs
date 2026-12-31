use std::sync::Arc;

use device_gym::errors::Refused;
use device_gym::not_taken::fix::{FixedSet, WorkoutFix};
use device_gym::not_taken::workouts::{NotTakenWorkout, Place, Remedy, WhyNotTaken};
use product_gym::ids::{MovementId, SetId, WorkoutId};
use product_gym::plan::Plan;
use product_gym::time::EpochMillis;
use product_gym::workout::NotedSet;

use crate::device::Device;
use crate::gym::{GymAnswerOut, HeldGym, MovementOut};
use crate::turn::FailureOut;
use crate::workout::{EpochOut, LoggedSetOut, SetValuesIn};

// What becomes of a workout that the account has not taken. One that was sent or given up since is left alone.
#[uniffi::export]
impl Device {
    // As it stands.
    pub fn retry_workout(&self, gym: Arc<HeldGym>, workout: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.retry_workout", || {
            let workout = WorkoutId::new(&workout).ok()?;

            Some(self.0.retry_workout(&gym.0, workout))
        })
    }

    // One that is open is over with its last set.
    pub fn keep_workout_as_finished(&self, gym: Arc<HeldGym>, workout: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.keep_workout_as_finished", || {
            let workout = WorkoutId::new(&workout).ok()?;

            Some(self.0.keep_workout_as_finished(&gym.0, workout))
        })
    }

    // As a person left it in its form.
    pub fn fix_workout(
        &self,
        gym: Arc<HeldGym>,
        workout: String,
        fix: WorkoutFixIn,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.fix_workout", || {
            let workout = WorkoutId::new(&workout).ok()?;

            Some(self.0.fix_workout(&gym.0, workout, fix.fix()?))
        })
    }

    // Nothing of it stands anywhere after this.
    pub fn discard_not_taken(&self, gym: Arc<HeldGym>, workout: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.discard_not_taken", || {
            let workout = WorkoutId::new(&workout).ok()?;

            Some(self.0.discard_not_taken(&gym.0, workout))
        })
    }
}

#[uniffi::export]
impl HeldGym {
    // The workouts that the account has not taken, the newest first.
    pub fn not_taken(&self) -> Result<Vec<NotTakenWorkoutOut>, FailureOut> {
        FailureOut::or_read("gym.not_taken", || {
            let workouts = self.0.shown().not_taken().all().iter();

            workouts.map(|not_taken| NotTakenWorkoutOut::new(not_taken, self)).collect()
        })
    }

    // What the account would refuse one for once it is mended so. None where the phone sees nothing, and where the workout is not there any more.
    pub fn trouble(
        &self,
        workout: String,
        fix: WorkoutFixIn,
    ) -> Result<Option<WhyNotTakenOut>, FailureOut> {
        FailureOut::or_read("gym.trouble", || {
            let workout = WorkoutId::new(&workout).ok()?;
            let not_taken = self.0.shown().not_taken().find(&workout)?;

            let trouble = fix.fix()?.and_then(|fix| self.0.shown().trouble(not_taken, &fix));
            match trouble {
                Ok(trouble) => trouble.as_ref().map(WhyNotTakenOut::from),
                Err(Refused::SetLoadFloor) => Some(WhyNotTakenOut::LoadUnderZero),
                Err(_) => Some(WhyNotTakenOut::Other { code: None }),
            }
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "NotTakenWorkout")]
pub struct NotTakenWorkoutOut {
    pub id: String,
    // None where it followed no routine and was given no name.
    pub name: Option<String>,
    // The routine it began from, by its name then.
    pub routine_name: Option<String>,
    pub started_at_ms: i64,
    // None while it is open.
    pub finished_at_ms: Option<i64>,
    // Whether these are only sets of a workout that has times of its own in the log.
    pub is_only_sets: bool,
    // None where a set of it cannot be weighed.
    pub volume_kg: Option<f64>,
    pub why: WhyNotTakenOut,
    // None where nothing is left but to discard it, or where the phone has yet to hear what became of its workout.
    pub remedy: Option<Remedies>,
    // In the order they were begun.
    pub movements: Vec<NotTakenMovementOut>,
}

impl NotTakenWorkoutOut {
    fn new(not_taken: &NotTakenWorkout, gym: &HeldGym) -> NotTakenWorkoutOut {
        let catalogue = gym.0.shown().program().catalogue();
        let workout = not_taken.held().workout();
        let logged = not_taken.held().logged();

        let movements = logged.movements().into_iter().map(|id| {
            let sets = not_taken.held().movement_sets(id).into_iter();
            NotTakenMovementOut {
                id: id.as_str().to_owned(),
                movement: catalogue.find(id).map(MovementOut::from),
                sets: sets.map(NotTakenSetOut::from).collect(),
            }
        });
        NotTakenWorkoutOut {
            id: not_taken.id().as_str().to_owned(),
            name: workout.shown_name().map(str::to_owned),
            routine_name: workout.plan().map(Plan::routine_name).map(str::to_owned),
            started_at_ms: EpochOut::millis(workout.started_at()),
            finished_at_ms: workout.finish().map(|finish| EpochOut::millis(finish.at())),
            is_only_sets: match not_taken.place() {
                Place::Missed(_) => true,
                Place::Own(_) | Place::Apart => false,
            },
            volume_kg: catalogue.volume_kg(logged.sets()),
            why: WhyNotTakenOut::from(not_taken.why()),
            remedy: not_taken.remedy().map(Remedies::from),
            movements: movements.collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "NotTakenMovement")]
pub struct NotTakenMovementOut {
    pub id: String,
    // None where the gym no longer has it.
    pub movement: Option<MovementOut>,
    pub sets: Vec<NotTakenSetOut>,
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "NotTakenSet")]
pub struct NotTakenSetOut {
    pub set: LoggedSetOut,
    pub done_at_ms: i64,
}

impl From<&NotedSet> for NotTakenSetOut {
    fn from(noted: &NotedSet) -> Self {
        NotTakenSetOut {
            set: LoggedSetOut::from(noted),
            done_at_ms: EpochOut::millis(noted.set().completed_at()),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "WhyNotTaken")]
pub enum WhyNotTakenOut {
    AccountWorkoutOpen,
    // It crosses another workout.
    Overlap,
    // Its times do not line up. The sets are those that were done outside of it.
    Undated { outside: Vec<String> },
    TooManySets { excess: u32 },
    MovementGone,
    // The workout is there, and these sets of it are not.
    SetsMissed,
    WorkoutDiscarded,
    ThereAlready,
    // What stood in its way is gone.
    Waits,
    // Below zero on a movement that nothing assists, as only a form can leave it.
    LoadUnderZero,
    // The code is the account's own word for it. None where the form itself is at fault.
    Other { code: Option<String> },
}

impl From<&WhyNotTaken> for WhyNotTakenOut {
    fn from(why: &WhyNotTaken) -> Self {
        match why {
            WhyNotTaken::AccountWorkoutOpen => WhyNotTakenOut::AccountWorkoutOpen,
            WhyNotTaken::Overlap => WhyNotTakenOut::Overlap,
            WhyNotTaken::Undated { outside } => WhyNotTakenOut::Undated {
                outside: outside.iter().map(|set| set.as_str().to_owned()).collect(),
            },
            WhyNotTaken::TooManySets { excess } => WhyNotTakenOut::TooManySets {
                excess: *excess as u32,
            },
            WhyNotTaken::MovementGone => WhyNotTakenOut::MovementGone,
            WhyNotTaken::SetsMissed => WhyNotTakenOut::SetsMissed,
            WhyNotTaken::WorkoutDiscarded => WhyNotTakenOut::WorkoutDiscarded,
            WhyNotTaken::ThereAlready => WhyNotTakenOut::ThereAlready,
            WhyNotTaken::Waits => WhyNotTakenOut::Waits,
            WhyNotTaken::Other { code } => WhyNotTakenOut::Other {
                code: Some(code.clone()),
            },
        }
    }
}

// What a person does first about it.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "Remedy")]
pub enum Remedies {
    KeepAsFinished,
    Fix,
    Retry,
}

impl From<Remedy> for Remedies {
    fn from(remedy: Remedy) -> Self {
        match remedy {
            Remedy::KeepAsFinished => Remedies::KeepAsFinished,
            Remedy::Fix => Remedies::Fix,
            Remedy::Retry => Remedies::Retry,
        }
    }
}

// A workout as a person left its form. A set the form leaves out is given up.
#[derive(uniffi::Record)]
#[uniffi(name = "WorkoutFix")]
pub struct WorkoutFixIn {
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    pub keeps_routine: bool,
    pub sets: Vec<FixedSetIn>,
}

impl WorkoutFixIn {
    // None for what no form of ours hands back.
    fn fix(self) -> Option<Result<WorkoutFix, Refused>> {
        let started_at = EpochMillis::entered(self.started_at_ms).ok()?;
        let finished_at = EpochMillis::entered(self.finished_at_ms).ok()?;
        let sets: Option<Vec<_>> = self.sets.into_iter().map(FixedSetIn::set).collect();
        let sets: Result<Vec<FixedSet>, Refused> = sets?.into_iter().collect();

        let keeps_routine = self.keeps_routine;
        Some(sets.map(|sets| {
            let fix = WorkoutFix::new(started_at, finished_at, sets);
            match keeps_routine {
                true => fix,
                false => fix.without_routine(),
            }
        }))
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "FixedSet")]
pub struct FixedSetIn {
    pub id: String,
    pub movement: String,
    pub values: SetValuesIn,
    pub done_at_ms: i64,
}

impl FixedSetIn {
    fn set(self) -> Option<Result<FixedSet, Refused>> {
        let id = SetId::new(&self.id).ok()?;
        let movement = MovementId::new(&self.movement).ok()?;
        let done_at = EpochMillis::entered(self.done_at_ms).ok()?;
        let values = self.values.values()?;

        Some(values.and_then(|values| FixedSet::new(id, movement, values, done_at)))
    }
}
