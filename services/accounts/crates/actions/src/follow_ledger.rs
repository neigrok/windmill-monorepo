use std::sync::Arc;

use domain::ledger::{LedgerCursor, LedgerFault, LedgerPage, SubscriptionLedger};

use crate::action::{Action, ActionError, Workbench};
use crate::copy_entries::{CopyEntries, ReadEntries};

// What one reading of the ledger came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LedgerStep {
    CaughtUp,
    // It says it has more, and gives none.
    Behind,
    // Another reader moved the copy meanwhile.
    Overtaken,
    Copied {
        conflicts: usize,
    },
    // The ledger was restored from a backup, and the copy made anew from all of it.
    Rebuilt {
        cause: &'static str,
        conflicts: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerReading {
    pub step: LedgerStep,
    // Where the copy stands now, and the ledger's newest event.
    pub seq: i64,
    pub latest_seq: i64,
    pub unknown_words: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FollowError {
    Ledger(LedgerFault),
    Action(ActionError),
}

impl From<LedgerFault> for FollowError {
    fn from(fault: LedgerFault) -> Self {
        Self::Ledger(fault)
    }
}

impl From<ActionError> for FollowError {
    fn from(error: ActionError) -> Self {
        Self::Action(error)
    }
}

// Reads the ledger on from where the copy stands, one page at a time.
pub struct FollowLedger<L> {
    workbench: Workbench,
    ledger: Arc<L>,
}

impl<L: SubscriptionLedger> FollowLedger<L> {
    const MOST_AT_ONCE: i64 = 500;

    pub fn new(workbench: Workbench, ledger: Arc<L>) -> Self {
        Self { workbench, ledger }
    }

    pub async fn follow(&self) -> Result<LedgerReading, FollowError> {
        let cursor = self.workbench.database.ledger_cursor().find().await;
        let from = cursor.map_err(ActionError::Store)?;
        let page = self.ledger.read(from.seq(), Self::MOST_AT_ONCE).await?;
        if let Some(cause) = from.restored_by(&page) {
            return self.rebuild(from, cause).await;
        }

        let to = from.past(&page).ok_or(LedgerFault("out-of-order".to_owned()))?;
        let seq = to.seq();
        let has_read_all = to.has_read_all(&page);
        let LedgerPage {
            epoch,
            entries,
            latest_seq,
            unknown_words,
        } = page;

        let step = match (entries.is_empty(), has_read_all) {
            (true, true) => LedgerStep::CaughtUp,
            (true, false) => LedgerStep::Behind,
            (false, _) => {
                let read = ReadEntries {
                    from,
                    to,
                    epoch,
                    entries,
                    is_whole: false,
                };
                let copied = CopyEntries::new(self.workbench.clone()).run(&read).await?;
                copied.map_or(LedgerStep::Overtaken, |conflicts| LedgerStep::Copied {
                    conflicts,
                })
            }
        };
        Ok(LedgerReading {
            step,
            seq,
            latest_seq,
            unknown_words,
        })
    }

    // Read to its newest event before anything is written: a part of it would take away what the rest gives.
    async fn rebuild(
        &self,
        from: LedgerCursor,
        cause: &'static str,
    ) -> Result<LedgerReading, FollowError> {
        let mut to = from.at_start();
        let mut entries = Vec::new();
        let mut unknown_words = Vec::new();
        let (epoch, latest_seq) = loop {
            let page = self.ledger.read(to.seq(), Self::MOST_AT_ONCE).await?;
            to = to.past(&page).ok_or(LedgerFault("out-of-order".to_owned()))?;
            let has_read_all = to.has_read_all(&page);
            if page.entries.is_empty() && !has_read_all {
                return Err(LedgerFault("behind".to_owned()).into());
            }

            entries.extend(page.entries);
            unknown_words.extend(page.unknown_words);
            if has_read_all {
                break (page.epoch, page.latest_seq);
            }
        };

        let seq = to.seq();
        let read = ReadEntries {
            from,
            to,
            epoch,
            entries,
            is_whole: true,
        };
        let copied = CopyEntries::new(self.workbench.clone()).run(&read).await?;
        Ok(LedgerReading {
            step: copied.map_or(LedgerStep::Overtaken, |conflicts| LedgerStep::Rebuilt {
                cause,
                conflicts,
            }),
            seq,
            latest_seq,
            unknown_words,
        })
    }
}
