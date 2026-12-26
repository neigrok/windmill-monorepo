use std::slice;
use std::sync::Arc;

use binding::door::read_account::{ReadAccount, ReadDesk, SnapshotAccount};
use binding::log_tables::{SetTable, WorkoutTable};
use binding::share_tables::WorkoutShareTable;
use product_gym::reads::shared_workout::SharedWorkout;
use product_gym::share::ShareToken;
use product_gym::time::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::store::Store;

// The workout a link opens, to whoever has the link. It writes nothing: a workout someone is in stays open.
pub struct ReadSharedWorkoutAction<S, W, T, K> {
    store: Arc<S>,
    desk: ReadDesk<W, T>,
    shares: K,
    clock: Arc<dyn Clock>,
}

impl<S, W, T, K> ReadSharedWorkoutAction<S, W, T, K>
where
    S: Store,
    W: WorkoutTable<S::Read>,
    T: SetTable<S::Read>,
    K: WorkoutShareTable<S::Read>,
{
    pub fn new(store: Arc<S>, desk: ReadDesk<W, T>, shares: K, clock: Arc<dyn Clock>) -> Self {
        Self {
            store,
            desk,
            shares,
            clock,
        }
    }

    // None alike for a link that is over, one that was ended and one that never was.
    pub async fn run(&self, token: &ShareToken) -> Result<Option<SharedWorkout>, StoreFault> {
        let now = EpochMillis::new(self.clock.now().get());

        let mut read = self.store.read().await?;
        let found = self.shares.find_by_token(&mut read, token).await?;
        let Some((owner, share)) = found.filter(|(_, share)| share.is_live(now)) else {
            return Ok(None);
        };

        let mut account = SnapshotAccount::new(&self.desk, owner, &mut read);
        let mut workouts = account.find_workouts(slice::from_ref(share.workout())).await?;
        let Some(workout) = workouts.pop() else {
            return Ok(None);
        };

        let movements = account.find_movements().await?;
        Ok(Some(SharedWorkout::new(workout, &movements)))
    }
}
