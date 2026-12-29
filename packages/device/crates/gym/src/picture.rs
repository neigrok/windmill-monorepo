use std::sync::Arc;

use device_kit::acts::Held;
use device_kit::refusals::Refusals;
use product_gym::movement::Seeds;
use product_gym::reads::program::LastTrainings;
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::workout::NotedWorkout;
use sync_replica::queries::binding::BindingQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::catalogue::{Catalogue, FormerNames};
use crate::errors::{ReadError, Refused, Unreadable};
use crate::history::logbook::Logbook;
use crate::history::unsent::UnsentWorkouts;
use crate::not_taken::fix::WorkoutFix;
use crate::not_taken::workouts::{GymBeside, NotTakenWorkout, NotTakenWorkouts, WhyNotTaken};
use crate::records::{GymScope, HeldGym};
use crate::refused_change::RefusedChange;
use crate::routines::{ListedRoutine, Program};
use crate::workout::discards::Discards;
use crate::workout::log::HeldLog;
use crate::workout::open::OpenWorkout;

// The gym at one moment: the routines, the movements, the workout a person is in and what the log is told by. All of it is one reading, so no screen shows a workout beside a routine of another moment.
#[derive(Clone, Debug, PartialEq)]
pub struct GymPicture {
    program: Program,
    workout: Result<Option<OpenWorkout>, Unreadable>,
    logbook: Result<Logbook, Unreadable>,
    refused: Option<RefusedChange>,
    not_taken: NotTakenWorkouts,
    is_whole: bool,
}

impl GymPicture {
    // A workout or a set that nobody can read shuts no routine, and a weigh-in like that shuts no workout.
    fn read(
        store: &mut LentStore<'_, '_>,
        seeds: &Seeds,
        now: EpochMillis,
    ) -> Result<GymPicture, ReadError> {
        let gym = HeldGym::read(store)?;
        let former_names = FormerNames::read(store)?;
        let catalogue = Catalogue::shown(gym.drawn(), seeds, &former_names)?;
        let is_whole = GymScope::new()?.is_whole(store)?;
        let refusals = Refusals::read(store, GymScope::PRODUCT)?;
        let discards = Discards::read(store)?;
        let program = Program::shown(gym.drawn(), catalogue)?;
        let catalogue = program.catalogue();

        let (workout, logbook, not_taken) = match HeldLog::shown(&gym, now) {
            Ok(log) => {
                let workouts: Arc<[NotedWorkout]> = log.workouts().into();
                // Until the whole log is here nobody can say which time was the last.
                let beside = match is_whole {
                    true => &workouts[..],
                    false => &[],
                };
                let open = OpenWorkout::read(store, &gym, &log, beside, catalogue);
                let logbook = Logbook::shown(gym.drawn(), workouts, now, is_whole);
                let not_taken = NotTakenWorkouts::new(
                    &refusals,
                    &discards,
                    &GymBeside {
                        log: &log,
                        routines: program.routines(),
                        catalogue,
                        is_whole,
                    },
                );
                (ReadError::answered(open)?, logbook, not_taken)
            }
            // Beside a log that nobody can read, nobody can say what of it is missing.
            Err(unreadable) => (
                Err(unreadable),
                Err(unreadable),
                NotTakenWorkouts::default(),
            ),
        };

        let refused = RefusedChange::newest(&refusals, &discards, &not_taken, catalogue);
        Ok(GymPicture {
            program,
            workout,
            logbook,
            refused,
            not_taken,
            is_whole,
        })
    }

    // With the sets of the open workout marked that something keeps on this phone.
    pub fn with_unsent(self, unsent: UnsentWorkouts) -> GymPicture {
        GymPicture {
            workout: self.workout.map(|open| open.map(|open| open.with_unsent(unsent))),
            ..self
        }
    }

    // Whether no part of it is shut by a record that nobody can read.
    pub fn is_readable(&self) -> bool {
        self.workout.is_ok() && self.logbook.is_ok()
    }

    // Whether all the person keeps in the gym is here. Until it is, a program without routines is not known to have none.
    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    // What the account did not take, and nobody has closed.
    pub fn refused(&self) -> Option<&RefusedChange> {
        self.refused.as_ref()
    }

    // The workouts the account has not taken, which stand nowhere but here.
    pub fn not_taken(&self) -> &NotTakenWorkouts {
        &self.not_taken
    }

    // What a workout that was not taken would be refused for once it is mended so, none where the phone sees nothing.
    pub fn trouble(
        &self,
        not_taken: &NotTakenWorkout,
        fix: &WorkoutFix,
    ) -> Result<Option<WhyNotTaken>, Refused> {
        let catalogue = self.program.catalogue();
        let mended = fix.applied_to(not_taken, catalogue)?;
        let Ok(logbook) = &self.logbook else {
            return Ok(None);
        };

        Ok(mended.trouble(logbook.workouts(), logbook.now(), catalogue))
    }

    pub fn program(&self) -> &Program {
        &self.program
    }

    // The routines as their list shows them.
    pub fn listed_routines(&self) -> Vec<ListedRoutine<'_>> {
        let whole_log = self.logbook.as_ref().ok().filter(|logbook| logbook.is_whole());
        let last_trainings = whole_log.map(Logbook::last_trainings);

        self.program.routines().listed(last_trainings.as_ref())
    }

    // The routine to begin with one tap: the one trained last by what is known, or the first of them where the log names none.
    pub fn routine_at_hand(&self) -> Option<&Routine> {
        let last_trainings = match &self.logbook {
            Ok(logbook) => logbook.last_trainings(),
            Err(_) => LastTrainings::default(),
        };
        let routines = self.program.routines().all().iter();

        routines.min_by(|left, right| last_trainings.compare(left, right))
    }

    // None where no workout is open, and an error where nobody can say whether one is.
    pub fn workout(&self) -> Result<Option<&OpenWorkout>, Unreadable> {
        match &self.workout {
            Ok(open) => Ok(open.as_ref()),
            Err(unreadable) => Err(*unreadable),
        }
    }

    // An error where a workout, a set or a weigh-in cannot be read, for a log that is short says something untrue.
    pub fn logbook(&self) -> Result<&Logbook, Unreadable> {
        self.logbook.as_ref().map_err(|unreadable| *unreadable)
    }
}

// The gym as the phone draws it at a moment, with whose it is, so what a person does to it goes to nobody else's.
#[derive(Clone)]
pub struct ReadGym<'s> {
    seeds: &'s Seeds,
    now: EpochMillis,
}

impl<'s> ReadGym<'s> {
    pub fn new(seeds: &'s Seeds, now: EpochMillis) -> ReadGym<'s> {
        ReadGym { seeds, now }
    }
}

impl ReadingFunction for ReadGym<'_> {
    type Answer = Result<Held<GymPicture>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let binding = store.read(&BindingQuery)?;
        let picture = GymPicture::read(store, self.seeds, self.now);

        ReadError::answered(picture.map(|picture| Held::new(binding, picture)))
    }
}
