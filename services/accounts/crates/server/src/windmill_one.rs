use std::sync::Arc;

use actions::action::{Action, ActionError, Workbench};
use actions::read_standing::ReadStanding;
use domain::account::{Account, Owners};
use domain::ledger::{ClaimRefusal, SignedTransaction, SubscriptionLedger};
use domain::membership::Standing;
use tokio_util::sync::CancellationToken;
use vendors::ai_grants::AiGrants;
use vendors::service_client::ServiceAddress;
use vendors::subscriptions::Subscriptions;

use crate::claim_lines::ClaimLines;
use crate::ledger_follower::{LedgerFollower, Reach};
use crate::owed_grants::OwedGrants;
use crate::owed_unbinds::OwedUnbinds;
use crate::sweep::Sweep;

// The two services Windmill One stands on. A paid period must reach the second, so neither is set without the other.
pub struct WindmillOneAddresses {
    pub subscriptions: ServiceAddress,
    pub ai: ServiceAddress,
}

// A purchase that is the account's now, and whether the copy, which every door goes by, shows it yet.
pub struct ClaimedPurchase {
    pub standing: Standing,
    pub is_shown: bool,
}

#[derive(Debug)]
pub enum ClaimError {
    Refused(ClaimRefusal),
    // Too many of the account's claims came before it.
    Crowded,
    Action(ActionError),
}

impl From<ClaimRefusal> for ClaimError {
    fn from(refusal: ClaimRefusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<ActionError> for ClaimError {
    fn from(error: ActionError) -> Self {
        Self::Action(error)
    }
}

// What is done for Windmill One beside answering who holds it: purchases claimed, the ledger copied, the owed brought.
pub struct WindmillOne {
    workbench: Workbench,
    ledger: Arc<Subscriptions>,
    grants: Arc<AiGrants>,
    follower: LedgerFollower,
    lines: ClaimLines,
}

impl WindmillOne {
    pub fn new(
        workbench: Workbench,
        addresses: WindmillOneAddresses,
    ) -> Result<Self, reqwest::Error> {
        let ledger = Arc::new(Subscriptions::new(addresses.subscriptions)?);
        Ok(Self {
            follower: LedgerFollower::new(workbench.clone(), Arc::clone(&ledger)),
            grants: Arc::new(AiGrants::new(addresses.ai)?),
            lines: ClaimLines::new(),
            ledger,
            workbench,
        })
    }

    pub async fn run(&self, stop: CancellationToken) {
        let grants = OwedGrants::new(self.workbench.clone(), Arc::clone(&self.grants));
        let unbinds = OwedUnbinds::new(self.workbench.clone(), Arc::clone(&self.ledger));
        tokio::join!(
            self.follower.follow(stop.clone()),
            grants.sweep(stop.clone()),
            unbinds.sweep(stop),
        );
    }

    pub async fn claim(
        &self,
        account: &Account,
        transaction: &SignedTransaction,
        owners: Arc<Owners>,
    ) -> Result<ClaimedPurchase, ClaimError> {
        let turn = self.lines.wait_for_turn(account.id()).await;
        let _turn = turn.ok_or(ClaimError::Crowded)?;

        let seq = self.ledger.claim(account.id(), transaction).await?;
        let reach = self.follower.reach(seq).await;
        if reach == Reach::PastTheLedger {
            tracing::error!(
                seq,
                "a claim was recorded past the end of the subscriptions' ledger"
            );
        }

        let standing = ReadStanding::new(self.workbench.clone(), owners).run(account).await?;
        Ok(ClaimedPurchase {
            standing,
            is_shown: reach == Reach::Reached,
        })
    }
}
