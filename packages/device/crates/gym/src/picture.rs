use std::collections::BTreeSet;
use std::sync::Arc;

use device_kit::acts::Held;
use device_kit::refusals::Refusals;
use product_gym::ids::MovementId;
use product_gym::movement::Seeds;
use product_gym::reads::last_time::LastSet;
use product_gym::reads::program::LastTrainings;
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::workout::{LoggedWorkout, NotedWorkout, Workout};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::undo_offers::UndoOffersQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::catalogue::{Catalogue, FormerNames};
use crate::errors::{ReadError, Refused, Unreadable};
use crate::history::logbook::{LogReach, Logbook};
use crate::history::unsent::UnsentSets;
use crate::not_taken::fix::WorkoutFix;
use crate::not_taken::workouts::{GymBeside, NotTakenWorkout, NotTakenWorkouts, WhyNotTaken};
use crate::records::{GymScope, GymView, HeldGym, StoredRecord};
use crate::refused_change::RefusedChange;
use crate::routines::{ListedRoutine, Program};
use crate::workout::discards::Discards;
use crate::workout::log::{HeldLog, StoredWorkout, WorkoutLog};
use crate::workout::open::{OpenWorkout, WorkoutMovement};

// How much of the gym a picture is read from: the part that a person sees first, which takes a fraction of the time, or all of it. Where the part cannot tell what they see, all of it is read at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    First,
    Whole,
}

// The log as a picture holds it.
#[derive(Clone, Debug, PartialEq)]
enum PictureLog {
    // What the part tells of the workouts that are over: when each routine was trained last, and of the movements that the open workout asked after their last sets.
    NotReadYet {
        last_trainings: LastTrainings,
        last_sets: Vec<LastSet>,
    },
    // An error where a workout, a set or a weigh-in cannot be read, for a log that is short says something untrue.
    Read(Result<Logbook, Unreadable>),
}

// The gym at one moment: the routines, the movements, the workout a person is in and what the log is told by. All of it is one reading, so no screen shows a workout beside a routine of another moment.
#[derive(Clone, Debug, PartialEq)]
pub struct GymPicture {
    program: Program,
    workout: Result<Option<OpenWorkout>, Unreadable>,
    log: PictureLog,
    refused: Option<RefusedChange>,
    not_taken: NotTakenWorkouts,
    is_whole: bool,
}

impl GymPicture {
    // How many workouts a part goes back for the last time of a movement.
    const MOST_LATEST: usize = 30;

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
                let open = OpenWorkout::read(store, gym.drawn(), &log, catalogue);
                // Until the whole log is here nobody can say which time was the last.
                let open = open.map(|open| match is_whole {
                    true => open.map(|open| open.with_last_times(&workouts)),
                    false => open,
                });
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
            log: PictureLog::Read(logbook),
            refused,
            not_taken,
            is_whole,
        })
    }

    // The part of it that a person sees first: the routines, every workout without its sets, and the sets of the few that the open one is told by. The rules are those of the whole, so nothing it tells changes once the whole is read. None where only the whole tells all of it.
    fn read_first(
        store: &mut LentStore<'_, '_>,
        seeds: &Seeds,
        now: EpochMillis,
    ) -> Result<Option<GymPicture>, ReadError> {
        if !GymPicture::is_told_by_part(store)? {
            return Ok(None);
        }

        let types = [
            GymScope::ROUTINE,
            GymScope::OWN_MOVEMENT,
            GymScope::MOVEMENT_OVERRIDE,
            GymScope::PREFERENCES,
            GymScope::WORKOUT,
        ];
        let view = GymView::drawn_types(store, &types)?;
        let former_names = FormerNames::read(store)?;
        let catalogue = Catalogue::shown(&view, seeds, &former_names)?;
        let is_whole = GymScope::new()?.is_whole(store)?;
        let program = Program::shown(&view, catalogue)?;

        // Whether a workout that nobody finished is over is told by its sets.
        let workouts = view.records(GymScope::WORKOUT, StoredRecord::workout)?;
        let (unfinished, finished): (Vec<StoredWorkout>, Vec<StoredWorkout>) =
            workouts.into_iter().partition(|stored| stored.workout().is_open());
        let mut sets = Vec::new();
        for stored in &unfinished {
            sets.extend(GymView::drawn_sets(store, stored.workout().id())?);
        }
        let log = HeldLog::new(WorkoutLog::new(unfinished, sets), None, now);

        let ended = log.workouts().into_iter().map(|noted| noted.workout().clone());
        let mut over: Vec<Workout> = ended.filter(|workout| !workout.is_open()).collect();
        over.extend(finished.iter().map(StoredWorkout::workout).cloned());
        over.sort_by(|left, right| right.compare_start(left));

        let open = OpenWorkout::read(store, &view, &log, program.catalogue())?;
        // Until the whole log is here nobody can say which time was the last.
        let latest = match &open {
            Some(open) if is_whole => GymPicture::fetch_latest(store, open, &over)?,
            Some(_) | None => Some(Vec::new()),
        };
        let Some(latest) = latest else {
            return Ok(None);
        };

        let last_trainings = Logbook::latest_trainings(&over.iter().collect::<Vec<_>>());
        let logged: Vec<LoggedWorkout> = latest.iter().map(NotedWorkout::logged).collect();
        Ok(Some(GymPicture {
            program,
            workout: Ok(open.map(|open| open.with_last_times(&latest))),
            log: PictureLog::NotReadYet {
                last_trainings,
                last_sets: LastSet::all(&logged),
            },
            refused: None,
            not_taken: NotTakenWorkouts::default(),
            is_whole,
        }))
    }

    // What was refused is told beside the whole log, and so is what may still be undone. Whoever is signed out has all of it in the queue, which is gone through once for each type, so for them the whole is the shorter way.
    fn is_told_by_part(store: &mut LentStore<'_, '_>) -> Result<bool, ReadError> {
        let binding = store.read(&BindingQuery)?;
        let is_signed_in = binding.is_some_and(|binding| binding.account().is_some());
        if !is_signed_in {
            return Ok(false);
        }

        let undoable = store.read(&UndoOffersQuery::new(GymScope::new()?.scope().clone()))?;
        let refusals = Refusals::read(store, GymScope::PRODUCT)?;
        Ok(undoable.offers().is_empty() && refusals.all().is_empty())
    }

    // The newest workouts back to the one that holds the last movement of the open one, none where that lies too far back for a part.
    fn fetch_latest(
        store: &mut LentStore<'_, '_>,
        open: &OpenWorkout,
        newest_first: &[Workout],
    ) -> Result<Option<Vec<NotedWorkout>>, ReadError> {
        let movements = open.movements().iter().map(WorkoutMovement::id);
        let mut missing: BTreeSet<&MovementId> = movements.collect();

        let mut latest = Vec::new();
        for workout in newest_first {
            if missing.is_empty() {
                break;
            }
            if latest.len() == GymPicture::MOST_LATEST {
                return Ok(None);
            }

            let sets = GymView::drawn_sets(store, workout.id())?;
            missing.retain(|movement| !sets.iter().any(|set| set.set().movement() == *movement));
            latest.push(NotedWorkout::new(workout.clone(), sets));
        }
        Ok(Some(latest))
    }

    // With the sets of the open workout marked that something keeps on this phone.
    pub fn with_unsent(self, unsent: UnsentSets) -> GymPicture {
        GymPicture {
            workout: self.workout.map(|open| open.map(|open| open.with_unsent(unsent))),
            ..self
        }
    }

    // Whether no part of it is shut by a record that nobody can read.
    pub fn is_readable(&self) -> bool {
        self.workout.is_ok() && !matches!(self.log, PictureLog::Read(Err(_)))
    }

    pub fn log_reach(&self) -> LogReach {
        match &self.log {
            PictureLog::NotReadYet { .. } => LogReach::NotReadYet,
            PictureLog::Read(Ok(logbook)) if logbook.is_whole() => LogReach::Whole,
            PictureLog::Read(Ok(_) | Err(_)) => LogReach::NotWhole,
        }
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
        let Some(logbook) = self.logbook() else {
            return Ok(None);
        };

        Ok(mended.trouble(logbook.workouts(), logbook.now(), catalogue))
    }

    pub fn program(&self) -> &Program {
        &self.program
    }

    // The routines as their list shows them.
    pub fn listed_routines(&self) -> Vec<ListedRoutine<'_>> {
        let last_trainings = self.last_trainings().filter(|_| self.is_whole);

        self.program.routines().listed(last_trainings.as_ref())
    }

    // The routine to begin with one tap: the one trained last by what is known, or the first of them where the log names none.
    pub fn routine_at_hand(&self) -> Option<&Routine> {
        let last_trainings = self.last_trainings().unwrap_or_default();
        let routines = self.program.routines().all().iter();

        routines.min_by(|left, right| last_trainings.compare(left, right))
    }

    // By the workouts on this phone, none where they cannot be read.
    fn last_trainings(&self) -> Option<LastTrainings> {
        match &self.log {
            PictureLog::NotReadYet { last_trainings, .. } => Some(last_trainings.clone()),
            PictureLog::Read(logbook) => logbook.as_ref().ok().map(Logbook::last_trainings),
        }
    }

    // The last set of each movement that was ever lifted, none until all of the log is here. Until it is read they are those that the open workout shows.
    pub fn last_sets(&self) -> Vec<LastSet> {
        match &self.log {
            PictureLog::NotReadYet { last_sets, .. } => last_sets.clone(),
            PictureLog::Read(Ok(logbook)) => logbook.last_sets(),
            PictureLog::Read(Err(_)) => Vec::new(),
        }
    }

    // None where no workout is open, and an error where nobody can say whether one is.
    pub fn workout(&self) -> Result<Option<&OpenWorkout>, Unreadable> {
        match &self.workout {
            Ok(open) => Ok(open.as_ref()),
            Err(unreadable) => Err(*unreadable),
        }
    }

    // None where it cannot be read, and until it is read.
    pub fn logbook(&self) -> Option<&Logbook> {
        match &self.log {
            PictureLog::NotReadYet { .. } => None,
            PictureLog::Read(logbook) => logbook.as_ref().ok(),
        }
    }
}

// The gym as the phone draws it at a moment, with whose it is, so what a person does to it goes to nobody else's.
#[derive(Clone)]
pub struct ReadGym<'s> {
    seeds: &'s Seeds,
    now: EpochMillis,
    reading: Reading,
}

impl<'s> ReadGym<'s> {
    pub fn new(seeds: &'s Seeds, now: EpochMillis, reading: Reading) -> ReadGym<'s> {
        ReadGym {
            seeds,
            now,
            reading,
        }
    }
}

impl ReadingFunction for ReadGym<'_> {
    type Answer = Result<Held<GymPicture>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let binding = store.read(&BindingQuery)?;
        let first = match self.reading {
            Reading::First => GymPicture::read_first(store, self.seeds, self.now),
            Reading::Whole => Ok(None),
        };
        let picture = match first {
            Ok(Some(first)) => Ok(first),
            // The whole tells which part of the gym a record shuts that nobody can read.
            Ok(None) | Err(ReadError::Unreadable(_)) => {
                GymPicture::read(store, self.seeds, self.now)
            }
            Err(ReadError::Turn(error)) => Err(ReadError::Turn(error)),
        };

        ReadError::answered(picture.map(|picture| Held::new(binding, picture)))
    }
}
