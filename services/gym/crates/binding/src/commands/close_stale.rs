use std::sync::Arc;

use product_gym::commands::close_stale_workouts::close_stale_workouts;
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, Locked};

use crate::desk::GymDesk;
use crate::log_tables::WorkoutTable;

// `gym.closeStale`: what the engine runs before a pull, so no device is told an abandoned workout is still open.
pub struct CloseStale<W, C> {
    desk: Arc<GymDesk<W, C>>,
}

impl<W, C> CloseStale<W, C> {
    pub fn new(desk: Arc<GymDesk<W, C>>) -> Self {
        Self { desk }
    }

    pub async fn run<T, L>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError>
    where
        L: Locked<T>,
        W: WorkoutTable<T>,
    {
        let mut rows = self.desk.rows(call.intent().scope());
        self.desk.find_open(call.intent().caller(), &mut rows, locked).await?;

        let changes = close_stale_workouts(&rows.open_workouts()?, self.desk.now(call));

        Ok(self.desk.answer(call, &changes, &rows))
    }
}
