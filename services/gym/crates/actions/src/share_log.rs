use std::sync::Arc;

use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, DoorAnswer, Undecided, WriteAction, Written};
use domain::commands::share_log::ShareLog;
use domain::ids::{AccountId, MovementId};
use domain::reads::history::{History, HistoryFilter, HistoryWorkout};
use domain::share::{LogShare, ShareMode};

use crate::close_stale::CloseStaleAction;
use crate::errors::WriteFailure;
use crate::writes::Writes;

// Makes a link to the log. An abandoned workout is closed first, or a snapshot would lack it for good.
pub struct ShareLogAction<W> {
    writes: Arc<W>,
}

impl<W: Writes> ShareLogAction<W> {
    pub fn new(writes: Arc<W>) -> Self {
        Self { writes }
    }

    pub async fn run(
        &self,
        account: &AccountId,
        asked: ShareLog,
    ) -> Result<DoorAnswer<LogShare>, WriteFailure> {
        match self.writes.write(account, CloseStaleAction).await? {
            DoorAnswer::Done(()) => {}
            DoorAnswer::Refused(refusal) => return Ok(DoorAnswer::Refused(refusal)),
            DoorAnswer::Stopped { code } => return Ok(DoorAnswer::Stopped { code }),
        }

        self.writes.write(account, MintLogShare(asked)).await
    }
}

// The link with what it froze, both of one instant. One already made under the id is the answer.
pub struct MintLogShare(ShareLog);

impl WriteAction for MintLogShare {
    type Answer = LogShare;

    const NAME: &'static str = "share_log";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<LogShare>, Undecided> {
        let now = account.now();
        let held = account.find_log_share(self.0.id()).await?;
        if let Some(standing) = self.0.standing(held, now)? {
            return Ok(Decided::new(standing, Written::Nothing));
        }

        let minted = self.0.minted(account.mint_token(), now);
        let frozen = match minted.mode() {
            ShareMode::Live => Vec::new(),
            ShareMode::Snapshot => {
                let log = account.find_log().await?;
                let performed: Vec<MovementId> =
                    log.iter().flat_map(|workout| workout.movements()).cloned().collect();
                let movements = account.find_movements(&performed.iter().collect()).await?;
                let workouts =
                    log.into_iter().map(|workout| HistoryWorkout::new(workout, &movements));

                let filter = HistoryFilter::new(minted.scope().period());
                History::new(workouts.collect(), &filter).into_workouts()
            }
        };

        account.add_log_share(&minted, &frozen).await?;
        Ok(Decided::new(minted, Written::Nothing))
    }
}
