use std::sync::Arc;

use binding::door::read_account::{ReadAccount, ReadDesk, SnapshotAccount};
use binding::log_tables::{SetTable, WorkoutTable};
use binding::share_tables::LogShareTable;
use product_gym::reads::history::{History, HistoryFilter, HistoryWorkout};
use product_gym::share::{LogShare, ShareMode, ShareToken};
use product_gym::time::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::store::Store;

// What a link to a log opens: the link's own terms, and what its reader asked for within them.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedLog {
    share: LogShare,
    history: History,
    read_at: EpochMillis,
}

impl SharedLog {
    pub fn share(&self) -> &LogShare {
        &self.share
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn read_at(&self) -> EpochMillis {
        self.read_at
    }
}

// The log a link opens, to whoever has the link: a snapshot's frozen workouts, or the owner's as they stand.
pub struct ReadSharedLogAction<S, W, T, G> {
    store: Arc<S>,
    desk: ReadDesk<W, T>,
    log_shares: G,
    clock: Arc<dyn Clock>,
}

impl<S, W, T, G> ReadSharedLogAction<S, W, T, G>
where
    S: Store,
    W: WorkoutTable<S::Read>,
    T: SetTable<S::Read>,
    G: LogShareTable<S::Read>,
{
    pub fn new(store: Arc<S>, desk: ReadDesk<W, T>, log_shares: G, clock: Arc<dyn Clock>) -> Self {
        Self {
            store,
            desk,
            log_shares,
            clock,
        }
    }

    // None alike for a link that is over, one that was ended and one that never was.
    pub async fn run(
        &self,
        token: &ShareToken,
        asked: HistoryFilter,
    ) -> Result<Option<SharedLog>, StoreFault> {
        let now = EpochMillis::new(self.clock.now().get());

        let mut read = self.store.read().await?;
        let found = self.log_shares.find_by_token(&mut read, token).await?;
        let Some((owner, share)) = found.filter(|(_, share)| share.is_live(now)) else {
            return Ok(None);
        };

        let workouts = match share.mode() {
            ShareMode::Snapshot => {
                self.log_shares.find_frozen(&mut read, &owner, share.id()).await?
            }
            ShareMode::Live => {
                let mut account = SnapshotAccount::new(&self.desk, owner, &mut read);
                let log = account.find_log().await?;
                let movements = account.find_movements().await?;
                log.into_iter().map(|workout| HistoryWorkout::new(workout, &movements)).collect()
            }
        };

        let filter = asked.within(share.scope().period());
        Ok(Some(SharedLog {
            history: History::new(workouts, &filter),
            share,
            read_at: now,
        }))
    }
}
