use binding::door::read_account::ReadAccount;
use product_gym::ids::MovementId;
use product_gym::reads::last_time::LastTime;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// A movement by the id it was asked for, and what was done the last time it was trained.
#[derive(Clone, Debug, PartialEq)]
pub enum LastTimeRead {
    Unknown(MovementId),
    Untrained(MovementId),
    Trained(MovementId, LastTime),
}

// The last time of each of these movements, in the order they are named.
pub struct ReadLastTimesAction {
    movements: Vec<MovementId>,
}

impl ReadLastTimesAction {
    pub fn new(movements: Vec<MovementId>) -> Self {
        Self { movements }
    }
}

impl ReadAction for ReadLastTimesAction {
    type Answer = Vec<LastTimeRead>;

    // Closing the workout someone is in would refuse every set after it.
    fn closes_stale(&self) -> bool {
        false
    }

    fn reads_whole_log(&self) -> bool {
        false
    }

    async fn read<A: ReadAccount>(
        &self,
        account: &mut A,
    ) -> Result<Vec<LastTimeRead>, ReadFailure> {
        let trained = account.find_last_trained(&self.movements).await?;
        let known = account.find_movements().await?;

        let reads = self.movements.iter().map(|movement| {
            if known.find(movement).is_none() {
                return LastTimeRead::Unknown(movement.clone());
            }

            match LastTime::new(movement, &trained) {
                Some(last) => LastTimeRead::Trained(movement.clone(), last),
                None => LastTimeRead::Untrained(movement.clone()),
            }
        });
        Ok(reads.collect())
    }
}
