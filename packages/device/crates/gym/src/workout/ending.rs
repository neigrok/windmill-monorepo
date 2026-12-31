use device_kit::draft::{Draft, RecordWrite};
use product_gym::commands::finish_workout::FinishWorkout;
use product_gym::time::EpochMillis;
use product_gym::workout::ClosedBy;
use sync_core::id::RecordId;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::Refused;
use crate::not_taken::copy::WorkoutCall;
use crate::records::{GymScope, Instant};
use crate::workout::held_workout::HeldWorkout;
use crate::workout::walk::Walk;

// How a person ends a workout: they finish it, and one that is over they may discard.
pub struct WorkoutEnding<'w>(&'w HeldWorkout);

impl<'w> WorkoutEnding<'w> {
    pub fn new(workout: &'w HeldWorkout) -> WorkoutEnding<'w> {
        WorkoutEnding(workout)
    }

    // Now, or at the last set where the phone's clock reads behind it.
    pub fn finish(&self) -> Result<Option<Draft>, Refused> {
        self.finish_at(self.0.now().max(self.0.logged().last_activity()))
    }

    // None where someone finished it before.
    pub fn finish_at(&self, at: EpochMillis) -> Result<Option<Draft>, Refused> {
        let logged = self.0.logged();
        if at < logged.last_activity() {
            return Err(Refused::WorkoutUndated);
        }

        let finish = FinishWorkout::new(self.0.id().clone(), at).landing(&logged);
        let finish = finish.map_err(|_| Refused::WorkoutUndated)?;
        if logged.workout().finish() == Some(finish) {
            return Ok(None);
        }

        let args = ObjectBuilder::new()
            .str("sessionId", self.0.id().as_str())
            .json("finishedAt", Instant::written(at));
        let closed_by = Json::String(ClosedBy::Finish.name().into());
        let predicted = RecordWrite::update(GymScope::WORKOUT, self.record())
            .with_value("finishedAt", Instant::written(finish.at()))
            .with_value("closedBy", closed_by);
        let draft = Draft::new().calling(WorkoutCall::FINISH, args.object()).predicting(predicted);
        Ok(Some(draft))
    }

    // One that someone may still be logging into is finished first.
    pub fn discard(&self) -> Result<Draft, Refused> {
        if !self.0.is_over() {
            return Err(Refused::WorkoutOpen(self.0.id().clone()));
        }

        let deletion = RecordWrite::delete(GymScope::WORKOUT, self.record());
        Ok(Draft::new().with(deletion))
    }

    // Its walk goes with it.
    pub fn without_walk(&self, draft: Draft, walk: &Walk) -> Draft {
        match walk.is_kept() {
            true => draft.with_device_row(&Walk::key(self.0.id()), None),
            false => draft,
        }
    }

    fn record(&self) -> RecordId {
        RecordId::named(self.0.id().as_str())
    }
}
