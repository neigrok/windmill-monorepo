use std::collections::BTreeMap;

use pages::clock::EpochMillis;
use pages::day::Day;

use crate::echo_account::EchoAccount;
use crate::echo_page::EchoPage;
use crate::ids::AccountId;
use crate::reconcile::PagePassages;
use crate::verdicts::Curation;
use crate::versions::{CuratorVersion, PipelineVersions};

// A change to more pages of an account than a step may load. Storage makes it in one statement, by the rule `apply` states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reopening {
    // The days after one whose passages changed.
    Later {
        day: Day,
        now: EpochMillis,
    },
    // Every page that ended under other versions.
    Outdated {
        served: PipelineVersions,
        now: EpochMillis,
    },
}

impl Reopening {
    // The page after it, or none where it stands as it was.
    pub fn apply(&self, page: EchoPage) -> Option<EchoPage> {
        match self {
            Reopening::Later { day, now } => {
                if page.day() <= *day {
                    return None;
                }
                page.history_changed(*now)
            }
            Reopening::Outdated { served, now } => page.version_moved(served, *now),
        }
    }
}

// What is stored of one page's echoes.
#[derive(Clone, Debug, PartialEq)]
pub enum EchoesWrite {
    // The refused go, the kept are added or renewed under this curator, but for one of a passage gone by then. The others stay.
    Curated {
        curation: Curation,
        curator: CuratorVersion,
    },
    // All of the page's are taken away.
    Cleared,
}

// What one step leaves to store, whole or not at all: refused where a page or an account it saves has moved since.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EchoBatch {
    accounts: BTreeMap<AccountId, EchoAccount>,
    pages: BTreeMap<(AccountId, Day), EchoPage>,
    passages: BTreeMap<(AccountId, Day), PagePassages>,
    echoes: BTreeMap<(AccountId, Day), EchoesWrite>,
    reopenings: BTreeMap<AccountId, Reopening>,
}

impl EchoBatch {
    pub fn new() -> EchoBatch {
        EchoBatch::default()
    }

    pub fn save_account(&mut self, account: EchoAccount) {
        self.accounts.insert(account.account().clone(), account);
    }

    pub fn save_page(&mut self, page: EchoPage) {
        self.pages.insert((page.account().clone(), page.day()), page);
    }

    // The passages of a day in place of those stored, and the echoes of those that vanished taken away. A new one is given an id.
    pub fn replace_passages(&mut self, account: &AccountId, day: Day, passages: PagePassages) {
        self.passages.insert((account.clone(), day), passages);
    }

    pub fn write_echoes(&mut self, account: &AccountId, day: Day, echoes: EchoesWrite) {
        self.echoes.insert((account.clone(), day), echoes);
    }

    pub fn reopen(&mut self, account: &AccountId, reopening: Reopening) {
        self.reopenings.insert(account.clone(), reopening);
    }

    pub fn accounts(&self) -> &BTreeMap<AccountId, EchoAccount> {
        &self.accounts
    }

    pub fn pages(&self) -> &BTreeMap<(AccountId, Day), EchoPage> {
        &self.pages
    }

    pub fn passages(&self) -> &BTreeMap<(AccountId, Day), PagePassages> {
        &self.passages
    }

    pub fn echoes(&self) -> &BTreeMap<(AccountId, Day), EchoesWrite> {
        &self.echoes
    }

    pub fn reopenings(&self) -> &BTreeMap<AccountId, Reopening> {
        &self.reopenings
    }
}
