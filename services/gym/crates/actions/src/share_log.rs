use std::sync::Arc;

use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, DoorAnswer, Undecided, WriteAction, Written};
use product_gym::commands::share_log::ShareLog;
use product_gym::ids::{AccountId, MovementId};
use product_gym::reads::history::{History, HistoryFilter, HistoryWorkout};
use product_gym::share::{LogShare, ShareMode};

use crate::close_stale::CloseStaleAction;
use crate::errors::WriteFailure;
use crate::reads::LogTurns;
use crate::writes::Writes;

// Makes a link to the log. An abandoned workout is closed first, or a snapshot would lack it for good.
pub struct ShareLogAction<W, L> {
    writes: Arc<W>,
    log_turns: Arc<L>,
}

impl<W: Writes, L: LogTurns> ShareLogAction<W, L> {
    pub fn new(writes: Arc<W>, log_turns: Arc<L>) -> Self {
        Self { writes, log_turns }
    }

    pub async fn run(
        &self,
        account: &AccountId,
        asked: ShareLog,
    ) -> Result<DoorAnswer<LogShare>, WriteFailure> {
        let turn = match asked.mode() {
            ShareMode::Snapshot => Some(self.log_turns.take().await?),
            ShareMode::Live => None,
        };

        match self.writes.write(account, CloseStaleAction).await? {
            DoorAnswer::Done(()) => {}
            DoorAnswer::Refused(refusal) => return Ok(DoorAnswer::Refused(refusal)),
            DoorAnswer::Stopped { code } => return Ok(DoorAnswer::Stopped { code }),
        }

        self.writes.write(account, MintLogShare { asked, _turn: turn }).await
    }
}

// The link with what it froze, both of one instant. One already made under the id is the answer.
pub struct MintLogShare<T> {
    asked: ShareLog,
    // Of the log a snapshot reads, kept until the write ends, its caller gone or not.
    _turn: Option<T>,
}

impl<T: Send + Sync> WriteAction for MintLogShare<T> {
    type Answer = LogShare;

    const NAME: &'static str = "share_log";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<LogShare>, Undecided> {
        let now = account.now();
        let held = account.find_log_share(self.asked.id()).await?;
        if let Some(standing) = self.asked.standing(held, now)? {
            return Ok(Decided::new(standing, Written::Nothing));
        }

        let minted = self.asked.minted(account.mint_token(), now);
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
