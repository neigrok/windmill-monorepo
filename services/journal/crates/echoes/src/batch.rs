use std::collections::{BTreeMap, BTreeSet};

use product_journal::clock::EpochMillis;
use product_journal::day::Day;

use crate::echo_account::EchoAccount;
use crate::echo_page::EchoPage;
use crate::ids::AccountId;
use crate::reconcile::PagePassages;
use crate::signals::EchoSignal;
use crate::verdicts::Curation;
use crate::versions::{CuratorVersion, PipelineVersions};

// A change to more pages of an account than a step decides on by name. The writer holds them all and makes `apply` of each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sweep {
    // The days after one whose passages changed are owed another look.
    Later {
        day: Day,
        now: EpochMillis,
    },
    // Every page that ended under other versions is owed one.
    Outdated {
        served: PipelineVersions,
        now: EpochMillis,
    },
    // No worker cuts a page while Echoes is off, so what was edited out since a page's cut goes now.
    EchoesOff,
}

impl Sweep {
    // The page after it, or none where it stands as it was.
    pub fn apply(&self, page: EchoPage) -> Option<EchoPage> {
        match self {
            Sweep::Later { day, now } => {
                if page.day() <= *day {
                    return None;
                }
                page.history_changed(*now)
            }
            Sweep::Outdated { served, now } => page.version_moved(served, *now),
            Sweep::EchoesOff => page.has_older_passages().then(|| page.without_passages()),
        }
    }

    // The earliest page it may change.
    pub fn first_day(&self) -> Day {
        match self {
            Sweep::Later { day, .. } => *day,
            Sweep::Outdated { .. } | Sweep::EchoesOff => Day::FIRST,
        }
    }
}

// The pages of one account that a write holds to its end: those of these days, and every one there is from a day on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageLocks {
    days: BTreeSet<Day>,
    all_from: Option<Day>,
}

impl PageLocks {
    pub fn new(days: BTreeSet<Day>, all_from: Option<Day>) -> PageLocks {
        PageLocks { days, all_from }
    }

    pub fn days(&self) -> &BTreeSet<Day> {
        &self.days
    }

    pub fn all_from(&self) -> Option<Day> {
        self.all_from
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

// What one step or one admission leaves to store, whole or not at all: refused where a page or an account it saves has moved since.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EchoBatch {
    accounts: BTreeMap<AccountId, EchoAccount>,
    pages: BTreeMap<(AccountId, Day), EchoPage>,
    sweeps: BTreeMap<AccountId, Sweep>,
    passages: BTreeMap<(AccountId, Day), PagePassages>,
    echoes: BTreeMap<(AccountId, Day), EchoesWrite>,
    signals: BTreeMap<AccountId, Vec<EchoSignal>>,
    forgotten_dismissals: BTreeSet<(AccountId, Day)>,
}

impl EchoBatch {
    pub fn new() -> EchoBatch {
        EchoBatch::default()
    }

    // One whose Echoes is off keeps no passage of a body its page had before.
    pub fn save_account(&mut self, account: EchoAccount) {
        if !account.is_on() {
            self.sweep(account.account(), Sweep::EchoesOff);
        }

        self.accounts.insert(account.account().clone(), account);
    }

    // The passages of a page saved without a cut go, and with them every echo from one or into one.
    pub fn save_page(&mut self, page: EchoPage) {
        self.pages.insert((page.account().clone(), page.day()), page);
    }

    pub fn sweep(&mut self, account: &AccountId, sweep: Sweep) {
        self.sweeps.insert(account.clone(), sweep);
    }

    // The passages of a day in place of those stored, and the echoes of those that vanished taken away. A new one is given an id.
    pub fn replace_passages(&mut self, account: &AccountId, day: Day, passages: PagePassages) {
        self.passages.insert((account.clone(), day), passages);
    }

    pub fn write_echoes(&mut self, account: &AccountId, day: Day, echoes: EchoesWrite) {
        self.echoes.insert((account.clone(), day), echoes);
    }

    // A reaction given twice is stored once, and one to an echo gone by then not at all.
    pub fn add_signal(&mut self, account: &AccountId, signal: EchoSignal) {
        self.signals.entry(account.clone()).or_default().push(signal);
    }

    // Every pair that was waved apart with a text of this day goes: a few words can be guessed from their hash.
    pub fn forget_dismissals(&mut self, account: &AccountId, day: Day) {
        self.forgotten_dismissals.insert((account.clone(), day));
    }

    pub fn accounts(&self) -> &BTreeMap<AccountId, EchoAccount> {
        &self.accounts
    }

    pub fn pages(&self) -> &BTreeMap<(AccountId, Day), EchoPage> {
        &self.pages
    }

    pub fn sweeps(&self) -> &BTreeMap<AccountId, Sweep> {
        &self.sweeps
    }

    pub fn passages(&self) -> &BTreeMap<(AccountId, Day), PagePassages> {
        &self.passages
    }

    pub fn echoes(&self) -> &BTreeMap<(AccountId, Day), EchoesWrite> {
        &self.echoes
    }

    pub fn signals(&self) -> &BTreeMap<AccountId, Vec<EchoSignal>> {
        &self.signals
    }

    pub fn forgotten_dismissals(&self) -> &BTreeSet<(AccountId, Day)> {
        &self.forgotten_dismissals
    }

    // The pages it writes, by account.
    pub fn locks(&self) -> BTreeMap<AccountId, PageLocks> {
        let mut locks: BTreeMap<AccountId, PageLocks> = BTreeMap::new();
        for (account, day) in self.pages.keys() {
            locks.entry(account.clone()).or_default().days.insert(*day);
        }
        for (account, sweep) in &self.sweeps {
            locks.entry(account.clone()).or_default().all_from = Some(sweep.first_day());
        }

        locks
    }

    // All that is saved of an account's pages, given those it holds: the batch's own, and each that its sweep changes.
    pub fn saved_pages(&self, account: &AccountId, held: Vec<EchoPage>) -> Vec<EchoPage> {
        let own = self.pages.values().filter(|page| page.account() == account);
        let mut pages: BTreeMap<Day, EchoPage> =
            held.into_iter().map(|page| (page.day(), page)).collect();
        pages.extend(own.map(|page| (page.day(), page.clone())));

        let sweep = self.sweeps.get(account);
        let saved = pages.into_values().filter_map(|page| {
            let is_own = self.pages.contains_key(&(account.clone(), page.day()));
            let swept = sweep.and_then(|sweep| sweep.apply(page.clone()));
            swept.or(is_own.then_some(page))
        });
        saved.collect()
    }
}

#[cfg(test)]
mod tests {
    use product_journal::document::{Document, Source};

    use crate::echo_account::EchoesAnswer;
    use crate::echo_page::{BodyHash, CutFrom, Derivation, DueCause, Settlement};
    use crate::rules::SelectionRules;
    use crate::versions::{EmbedVersion, SegmentVersion};
    use crate::work::{RecentJudgements, UnansweredCalls};

    use super::*;

    fn day(number: u32) -> Day {
        Day::new(&format!("2026-10-{number:02}")).unwrap()
    }

    // A page that was judged under other versions than are served now, and cut when it said "Big task".
    fn judged(number: u32, body: &str) -> EchoPage {
        let document = Document::new(body.to_owned(), Source::Typed);
        let account = AccountId::new("John Doe");
        let first = EchoPage::first(account, day(number), &document, EpochMillis::new(0));

        let old = PipelineVersions::served(EmbedVersion::new("old"), &SelectionRules::SHIPPED);
        let cut = CutFrom::new(
            BodyHash::new("Big task"),
            SegmentVersion::new("segment"),
            EmbedVersion::new("old"),
        );
        EchoPage::held(
            first.account().clone(),
            first.day(),
            *first.content(),
            Derivation::Settled(Settlement::Derived),
            first.version(),
        )
        .with_record(
            Some(cut),
            Some(old),
            RecentJudgements::default(),
            0,
            UnansweredCalls::default(),
        )
    }

    #[test]
    fn a_sweep_is_made_of_every_page_that_is_held_and_no_other_page_is_saved_unasked() {
        let account = AccountId::new("John Doe");
        let now = EpochMillis::new(1_000);
        let saved = |sweep: Option<Sweep>| {
            let mut batch = EchoBatch::new();
            batch.save_page(judged(1, "Big task").without_passages());
            sweep.into_iter().for_each(|sweep| batch.sweep(&account, sweep));

            let held = [(1, "Big task"), (2, "Small task"), (3, "Big task")];
            let pages =
                batch.saved_pages(&account, held.map(|(day, body)| judged(day, body)).into());
            let pages = pages.iter().map(|page| (page.day(), page.cut().is_some(), page.cause()));
            (batch.locks()[&account].clone(), pages.collect::<Vec<_>>())
        };
        let held = |all_from| PageLocks::new([day(1)].into(), all_from);

        assert_eq!(saved(None), (held(None), vec![(day(1), false, None)]));

        let history = Some(DueCause::HistoryChanged);
        assert_eq!(
            saved(Some(Sweep::Later { day: day(1), now })),
            (
                held(Some(day(1))),
                vec![
                    (day(1), false, None),
                    (day(2), true, history),
                    (day(3), true, history)
                ]
            )
        );

        let served = PipelineVersions::served(EmbedVersion::new("new"), &SelectionRules::SHIPPED);
        let version = Some(DueCause::VersionMoved);
        assert_eq!(
            saved(Some(Sweep::Outdated { served, now })),
            (
                held(Some(Day::FIRST)),
                vec![
                    (day(1), false, version),
                    (day(2), true, version),
                    (day(3), true, version)
                ]
            )
        );

        // The second page says another thing than when it was cut.
        assert_eq!(
            saved(Some(Sweep::EchoesOff)),
            (
                held(Some(Day::FIRST)),
                vec![(day(1), false, None), (day(2), false, None)]
            )
        );
    }

    #[test]
    fn an_account_saved_with_echoes_off_has_what_was_edited_out_swept() {
        let sweeps = |is_on: bool| {
            let answer = EchoesAnswer::new(is_on, EpochMillis::new(1_000));
            let mut batch = EchoBatch::new();
            batch
                .save_account(EchoAccount::first(AccountId::new("John Doe")).hear(answer).unwrap());
            batch.sweeps().values().cloned().collect::<Vec<_>>()
        };

        assert_eq!(sweeps(true), []);
        assert_eq!(sweeps(false), [Sweep::EchoesOff]);
    }
}
