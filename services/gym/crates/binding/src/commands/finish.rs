use std::collections::BTreeSet;
use std::sync::Arc;

use domain::commands::finish_workout::FinishWorkout;
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, Locked};

use crate::commands::call_args::CallArgs;
use crate::commands::desk::CommandDesk;
use crate::declarations::{GymLink, GymType};
use crate::wire::WireValue;

// `gym.finish`: the lifter ends a workout, or says when one the server closed was really over.
pub struct FinishSession<W, C> {
    desk: Arc<CommandDesk<W, C>>,
}

impl<W, C> FinishSession<W, C> {
    pub fn new(desk: Arc<CommandDesk<W, C>>) -> Self {
        Self { desk }
    }

    pub async fn run<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let args = CallArgs::new(call.args());
        let id = args.required("sessionId", WireValue::workout_id)?;
        let finished_at = args.required("finishedAt", WireValue::instant)?;

        let mut rows = self.desk.rows(call);
        let ids = BTreeSet::from([id.as_str()]);
        rows.find(GymType::Workout, &ids, locked).await?;
        rows.find_linked(GymLink::SetWorkout, &ids, locked).await?;

        let held = rows.logged_workout(&id)?;
        let changes = FinishWorkout::new(id, finished_at)
            .run(&held)
            .map_err(|refusal| self.desk.refused(refusal))?;

        Ok(self.desk.answer(call, &changes, &rows))
    }
}
