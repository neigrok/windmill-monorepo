use binding::door::read_account::ReadAccount;
use product_gym::errors::Refusal;
use product_gym::ids::MovementId;
use product_gym::reads::stats::Statistics;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// The whole log by its weeks and by its movements, or by the one that is asked for.
pub struct ReadStatisticsAction {
    movement: Option<MovementId>,
}

impl ReadStatisticsAction {
    pub fn new(movement: Option<MovementId>) -> Self {
        Self { movement }
    }
}

impl ReadAction for ReadStatisticsAction {
    type Answer = Statistics;

    fn closes_stale(&self) -> bool {
        true
    }

    fn reads_whole_log(&self) -> bool {
        true
    }

    async fn read<A: ReadAccount>(&self, account: &mut A) -> Result<Statistics, ReadFailure> {
        if let Some(asked) = &self.movement {
            let movements = account.find_movements().await?;
            if movements.find(asked).is_none() {
                return Err(Refusal::UnknownMovement(asked.clone()).into());
            }
        }

        let log = account.find_log().await?;
        let statistics = Statistics::new(&log);
        match &self.movement {
            Some(asked) => Ok(statistics.for_movement(asked)),
            None => Ok(statistics),
        }
    }
}
