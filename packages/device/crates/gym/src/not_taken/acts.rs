use device_kit::draft::Draft;
use product_gym::errors::RecordRef;
use product_gym::ids::{SetId, WorkoutId};
use product_gym::movement::Seeds;
use sync_replica_sqlite::function::WritingDesk;

use crate::catalogue::{Catalogue, FormerNames};
use crate::errors::{DraftError, Refused};
use crate::not_taken::fix::WorkoutFix;
use crate::not_taken::resend::WorkoutResend;
use crate::not_taken::workouts::NotTakenWorkouts;
use crate::records::HeldGym;
use crate::workout::acts::WorkoutAct;
use crate::workout::held_workout::HeldWorkout;
use crate::workout::log::{HeldLog, StoredWorkout};
use crate::workout::sets::{NewSet, SetBook};
use crate::workout::walk::Walk;

// What becomes of a workout that the account has not taken. Each lets go of the refusals in the write that carries them on, so it stands in one place whenever the phone dies.
#[derive(Clone, Debug, PartialEq)]
pub enum NotTakenAct {
    // As it stands: one that is open goes on, where the account has none open.
    Retry,
    // After a retry that put sets back into their workout: those that no time of it holds, as they were mended if they were.
    RetryRest(Option<WorkoutFix>),
    // One that is open is over with its last set.
    KeepAsFinished,
    Fix(WorkoutFix),
    Discard,
}

impl NotTakenAct {
    // One that is not there any more was sent, or given up, and nothing is left to do but tell a person who mended it.
    pub fn draft(
        &self,
        id: &WorkoutId,
        desk: &mut WritingDesk<'_, '_>,
        seeds: &Seeds,
    ) -> Result<Option<Draft>, DraftError> {
        let fresh = WorkoutAct::mint_workout(desk)?;
        let gym = HeldGym::read(desk.store())?;
        let log = HeldLog::shown(&gym, WorkoutAct::now(desk))?;
        let catalogue = Catalogue::shown(gym.drawn(), seeds, &FormerNames::read(desk.store())?)?;
        let workouts = NotTakenWorkouts::read(desk.store(), &gym, &log, &catalogue)?;
        let found = workouts.find(id);

        match self {
            NotTakenAct::Retry | NotTakenAct::KeepAsFinished => {
                let Some(not_taken) = found else {
                    return Ok(None);
                };
                let ends = *self == NotTakenAct::KeepAsFinished;
                Ok(WorkoutResend::new(not_taken, &log).draft(fresh, ends)?)
            }
            NotTakenAct::RetryRest(fix) => {
                let Some(not_taken) = found else {
                    return Ok(None);
                };
                let left = match fix {
                    Some(fix) => fix.applied_to(not_taken, &catalogue)?,
                    None => not_taken.clone(),
                };
                Ok(WorkoutResend::new(&left, &log).rest_draft(fresh))
            }
            NotTakenAct::Fix(fix) => {
                let Some(not_taken) = found else {
                    return Err(Refused::Gone(RecordRef::Workout(id.clone())).into());
                };
                let fixed = fix.applied_to(not_taken, &catalogue)?;
                Ok(WorkoutResend::new(&fixed, &log).draft(fresh, true)?)
            }
            NotTakenAct::Discard => {
                Ok(found.map(|not_taken| WorkoutResend::new(not_taken, &log).discard()))
            }
        }
    }

    // The first of those that go again by themselves, none where no such one is left.
    pub fn sent_by_itself(
        desk: &mut WritingDesk<'_, '_>,
        seeds: &Seeds,
    ) -> Result<Option<Draft>, DraftError> {
        let fresh = WorkoutAct::mint_workout(desk)?;
        let gym = HeldGym::read(desk.store())?;
        let log = HeldLog::shown(&gym, WorkoutAct::now(desk))?;
        let catalogue = Catalogue::shown(gym.drawn(), seeds, &FormerNames::read(desk.store())?)?;
        let workouts = NotTakenWorkouts::read(desk.store(), &gym, &log, &catalogue)?;

        match workouts.all().iter().find(|not_taken| not_taken.goes_by_itself()) {
            Some(not_taken) => Ok(WorkoutResend::new(not_taken, &log).draft(fresh, true)?),
            None => Ok(None),
        }
    }

    // A set logged at the rack in the very moment its workout was refused. The workout begins once more with it, all in one write.
    pub fn logged_on(
        set: &NewSet,
        id: SetId,
        workout: &WorkoutId,
        gym: &HeldGym,
        catalogue: &Catalogue,
        desk: &mut WritingDesk<'_, '_>,
    ) -> Result<Draft, DraftError> {
        let log = HeldLog::shown(gym, WorkoutAct::now(desk))?;
        let workouts = NotTakenWorkouts::read(desk.store(), gym, &log, catalogue)?;
        let open = workouts.find(workout).filter(|not_taken| not_taken.held().workout().is_open());
        let Some(not_taken) = open else {
            return Err(Refused::Gone(RecordRef::Workout(workout.clone())).into());
        };

        let beginning = StoredWorkout::new(not_taken.held().workout().clone(), None);
        let begun = HeldWorkout::new(beginning, not_taken.held().sets().to_vec(), log.now());
        let walk = Walk::read(desk.store(), workout)?;
        let logged = set.draft(id, &SetBook::new(&begun, catalogue, gym.drawn()), walk)?;
        Ok(WorkoutResend::new(not_taken, &log).begun_beside(logged))
    }
}
