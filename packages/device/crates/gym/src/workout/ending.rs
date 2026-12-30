use device_kit::draft::{Draft, RecordWrite};
use product_gym::commands::finish_workout::FinishWorkout;
use product_gym::ids::WorkoutId;
use product_gym::time::EpochMillis;
use product_gym::workout::ClosedBy;
use sync_core::id::RecordId;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::Refused;
use crate::not_taken::copy::WorkoutCall;
use crate::records::{GymScope, Instant};
use crate::workout::log::HeldLog;
use crate::workout::walk::Walk;

// How a person ends a workout: they finish it, and one that is over they may discard.
pub struct WorkoutEnding<'l> {
    id: &'l WorkoutId,
    log: &'l HeldLog,
}

impl<'l> WorkoutEnding<'l> {
    pub fn new(id: &'l WorkoutId, log: &'l HeldLog) -> WorkoutEnding<'l> {
        WorkoutEnding { id, log }
    }

    // Now, or at the last set where the phone's clock reads behind it.
    pub fn finish(&self) -> Result<Option<Draft>, Refused> {
        let standing = self.log.standing(self.id)?;
        let logged = self.log.stored().logged(standing.workout());

        self.finish_at(self.log.now().max(logged.last_activity()))
    }

    // None where someone finished it before.
    pub fn finish_at(&self, at: EpochMillis) -> Result<Option<Draft>, Refused> {
        let standing = self.log.standing(self.id)?;
        let logged = self.log.stored().logged(standing.workout());
        if at < logged.last_activity() {
            return Err(Refused::WorkoutUndated);
        }

        let finish = FinishWorkout::new(self.id.clone(), at).landing(&logged);
        let finish = finish.map_err(|_| Refused::WorkoutUndated)?;
        if standing.workout().finish() == Some(finish) {
            return Ok(None);
        }

        let args = ObjectBuilder::new()
            .str("sessionId", self.id.as_str())
            .json("finishedAt", Instant::written(at));
        let closed_by = Json::String(ClosedBy::Finish.name().into());
        let predicted = RecordWrite::update(GymScope::WORKOUT, self.record())
            .with_value("finishedAt", Instant::written(finish.at()))
            .with_value("closedBy", closed_by);
        let draft = Draft::new().calling(WorkoutCall::FINISH, args.object()).predicting(predicted);
        Ok(Some(draft))
    }

    // One that someone may still be logging into is finished first, and one that is not drawn is discarded already.
    pub fn discard(&self) -> Result<Option<Draft>, Refused> {
        let Some(drawn) = self.log.drawn().find(self.id) else {
            return Ok(None);
        };
        if !self.log.stored().logged(drawn.workout()).is_closed(self.log.now()) {
            return Err(Refused::WorkoutOpen(self.id.clone()));
        }

        let deletion = RecordWrite::delete(GymScope::WORKOUT, self.record());
        Ok(Some(Draft::new().with(deletion)))
    }

    // Its walk goes with it.
    pub fn without_walk(&self, draft: Draft, walk: &Walk) -> Draft {
        match walk.is_kept() {
            true => draft.with_device_row(&Walk::key(self.id), None),
            false => draft,
        }
    }

    fn record(&self) -> RecordId {
        RecordId::named(self.id.as_str())
    }
}
