use std::collections::{BTreeSet, HashSet};

use domain::account::AccountId;
use domain::batch::Batch;
use domain::ledger::{LedgerCursor, LedgerEntry, LedgerEvent};
use domain::ledger_copy::LedgerCopy;
use domain::period_grant::PeriodGrant;

use crate::action::{Action, AttemptError, Workbench};

// Events read from the ledger, and between which two places of it they lie.
pub struct ReadEntries {
    pub from: LedgerCursor,
    pub to: LedgerCursor,
    pub epoch: String,
    pub entries: Vec<LedgerEntry>,
    // They are the whole ledger, so whoever it does not name holds nothing.
    pub is_whole: bool,
}

// Writes what they come to here together with how far was read, so that no event counts twice and none is lost.
pub struct CopyEntries {
    workbench: Workbench,
}

impl CopyEntries {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for CopyEntries {
    type Input = ReadEntries;
    // How many periods another account had before. None where another reader moved the copy meanwhile.
    type Outcome = Option<usize>;

    async fn attempt(&self, read: &ReadEntries) -> Result<Option<usize>, AttemptError> {
        let database = &self.workbench.database;
        if database.ledger_cursor().find().await? != read.from {
            return Ok(None);
        }

        let periods: Vec<_> = read
            .entries
            .iter()
            .filter_map(|entry| match &entry.event {
                LedgerEvent::Period(_, period) => Some(period.id),
                LedgerEvent::Milestone(_) | LedgerEvent::Other => None,
            })
            .collect();
        let grants = database.period_grants().find_all(&periods).await?;

        let named = read.entries.iter().filter_map(LedgerEntry::account);
        let holders = grants.iter().filter_map(PeriodGrant::account);
        let accounts: Vec<AccountId> =
            named.chain(holders).collect::<BTreeSet<_>>().into_iter().collect();
        let standing = database.accounts().find_standing(&accounts).await?;

        let now = self.workbench.clock.now();
        let known: HashSet<AccountId> = standing.iter().copied().collect();
        let copy = LedgerCopy::new(&read.entries, &read.epoch, &known, grants, now);
        let conflicts = copy.conflicts();

        let mut batch = Batch::new();
        batch.hold_accounts(standing);
        batch.move_ledger_cursor(read.to.clone());
        if read.is_whole {
            batch.replace_entitlements();
        }
        let (entitlements, grants, events) = copy.into_parts();
        for entitlement in entitlements {
            batch.save_entitlement(entitlement);
        }
        for grant in grants {
            batch.save_grant(grant);
        }
        for event in events {
            batch.record_event(event);
        }
        database.commit(&batch, now).await?;

        Ok(Some(conflicts))
    }
}
