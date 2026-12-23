use binding::door::read_account::ReadAccount;
use domain::reads::stats::Statistics;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// The whole log by its weeks and by its movements.
pub struct ReadStatisticsAction;

impl ReadAction for ReadStatisticsAction {
    type Answer = Statistics;

    fn closes_stale(&self) -> bool {
        true
    }

    async fn read<A: ReadAccount>(&self, account: &mut A) -> Result<Statistics, ReadFailure> {
        let log = account.find_log().await?;
        Ok(Statistics::new(&log))
    }
}
