use std::collections::{BTreeMap, BTreeSet};

use echoes::batch::{EchoBatch, EchoesWrite, PageLocks};
use echoes::derivation::DueAccount;
use echoes::echo_account::EchoAccount;
use echoes::echo_page::{DueCause, EchoPage};
use echoes::ids::{AccountId, EchoId, PassageId, Version};
use echoes::reconcile::StoredPassage;
use echoes::retrieval::EmbeddedPassage;
use echoes::versions::{EmbedVersion, PipelineVersions};
use product_journal::clock::EpochMillis;
use product_journal::day::Day;

// A page's passages, and the embedder that placed them all.
pub struct PlacedPassages {
    pub embed: EmbedVersion,
    pub rows: Vec<StoredPassage>,
}

// Storage in small: its rows, its versions, and a batch written whole or not at all.
#[derive(Default)]
pub struct Store {
    pub accounts: BTreeMap<AccountId, EchoAccount>,
    pub pages: BTreeMap<(AccountId, Day), EchoPage>,
    pub passages: BTreeMap<(AccountId, Day), PlacedPassages>,
    // Each page's echoes, and the day each points at.
    pub echoes: BTreeMap<(AccountId, Day), BTreeMap<EchoId, Day>>,
    minted: i64,
}

impl Store {
    pub fn find_pages(&self, account: &AccountId, locks: &PageLocks) -> Vec<EchoPage> {
        let pages = self.pages.values().filter(|page| page.account() == account);
        let named = pages.filter(|page| {
            let is_past = locks.all_from().is_some_and(|from| from <= page.day());
            is_past || locks.days().contains(&page.day())
        });

        named.cloned().collect()
    }

    pub fn save_page(&mut self, page: EchoPage) {
        let moved = Version::new(page.version().value() + 1);
        let row = EchoPage::held(
            page.account().clone(),
            page.day(),
            *page.content(),
            page.derivation(),
            moved,
        );
        let record = row.with_record(
            page.cut().cloned(),
            page.derived().cloned(),
            page.judged().clone(),
            page.attempts(),
            page.unanswered(),
        );

        self.pages.insert((page.account().clone(), page.day()), record);
    }

    pub fn save_account(&mut self, account: EchoAccount) {
        let moved = Version::new(account.version().value() + 1);
        let row = EchoAccount::held(
            account.account().clone(),
            account.answer(),
            account.held_until(),
            account.served_at(),
            account.judged().clone(),
            account.cuts(),
            moved,
        );
        let row = row.with_paid_answer(account.paid_at());

        self.accounts.insert(account.account().clone(), row);
    }

    // Whether it was written: not where a row it saves has moved since it was loaded.
    pub fn write(&mut self, batch: &EchoBatch) -> bool {
        let is_moved_account = |(id, account): (&AccountId, &EchoAccount)| {
            self.accounts.get(id).map(EchoAccount::version) != Some(account.version())
        };
        let is_moved_page = |(key, page): (&(AccountId, Day), &EchoPage)| {
            self.pages.get(key).map_or(Version::UNSTORED, EchoPage::version) != page.version()
        };
        if batch.accounts().iter().any(is_moved_account) || batch.pages().iter().any(is_moved_page)
        {
            return false;
        }

        for account in batch.accounts().values() {
            self.save_account(account.clone());
        }
        for (account, locks) in &batch.locks() {
            for page in batch.saved_pages(account, self.find_pages(account, locks)) {
                if page.cut().is_none() {
                    self.passages.remove(&(account.clone(), page.day()));
                }
                self.save_page(page);
            }
        }

        for (key, passages) in batch.passages() {
            let mut rows = Vec::new();
            for passage in passages.passages() {
                self.minted += 1;
                let id = passage.id().unwrap_or(PassageId::new(self.minted));
                rows.push(StoredPassage::new(
                    id,
                    passage.passage().clone(),
                    passage.embedding().clone(),
                    passages.embed().clone(),
                ));
            }

            let embed = passages.embed().clone();
            self.passages.insert(key.clone(), PlacedPassages { embed, rows });
        }

        let rows = self.passages.values().flat_map(|placed| &placed.rows);
        let standing: BTreeSet<PassageId> = rows.map(StoredPassage::id).collect();
        for echoes in self.echoes.values_mut() {
            echoes.retain(|echo, _| {
                standing.contains(&echo.trigger()) && standing.contains(&echo.matched())
            });
        }
        for (key, write) in batch.echoes() {
            let echoes = self.echoes.entry(key.clone()).or_default();
            match write {
                EchoesWrite::Curated { curation, .. } => {
                    echoes.retain(|echo, _| !curation.refused().contains(echo));
                    let kept =
                        curation.kept().iter().map(|echo| echo.pairing()).filter(|pairing| {
                            let echo = pairing.echo();
                            standing.contains(&echo.trigger()) && standing.contains(&echo.matched())
                        });
                    echoes.extend(kept.map(|pairing| (pairing.echo(), pairing.match_day())));
                }
                EchoesWrite::Cleared => echoes.clear(),
            }
        }

        true
    }

    // The account's passages that this embedder placed.
    pub fn find_newest(&self, account: &AccountId, embed: &EmbedVersion) -> Vec<EmbeddedPassage> {
        self.passages
            .iter()
            .filter(|((owner, _), placed)| owner == account && placed.embed == *embed)
            .flat_map(|((_, day), placed)| {
                placed.rows.iter().map(|row| row.clone().into_embedded(*day))
            })
            .collect()
    }

    pub fn find_days_pointing_at(&self, account: &AccountId, day: Day) -> Vec<Day> {
        self.echoes
            .iter()
            .filter(|((owner, _), echoes)| {
                owner == account && echoes.values().any(|matched| *matched == day)
            })
            .map(|((_, pointing), _)| *pointing)
            .collect()
    }

    // What another page may find of this one: each passage, and the embedder it is compared under.
    pub fn findable(&self, key: &(AccountId, Day)) -> BTreeSet<(PassageId, String)> {
        let placed = self.passages.get(key).into_iter();

        placed
            .flat_map(|placed| {
                placed.rows.iter().map(|row| (row.id(), placed.embed.as_str().to_owned()))
            })
            .collect()
    }

    pub fn due(&self, account: &EchoAccount) -> DueAccount {
        let owed = self.pages.values().filter(|page| page.account() == account.account());
        DueAccount::new(account.clone(), owed.cloned().collect())
    }

    // The few rows storage is asked for in place of all: one claimed, and the newest ready of each kind.
    pub fn due_in_few_rows(
        &self,
        account: &EchoAccount,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> DueAccount {
        let owed: Vec<&EchoPage> = self
            .pages
            .values()
            .filter(|page| page.account() == account.account() && page.cause().is_some())
            .collect();

        let mut few: BTreeMap<Day, EchoPage> = BTreeMap::new();
        if let Some(claimed) = owed.iter().find(|page| page.is_claimed(now)) {
            few.insert(claimed.day(), (*claimed).clone());
        }

        let mut newest: BTreeMap<(u8, bool, bool, bool, bool), &EchoPage> = BTreeMap::new();
        for page in owed.iter().filter(|page| page.is_ready(now)) {
            let cause = match page.cause() {
                Some(DueCause::Saved { .. }) => 0,
                Some(DueCause::MatchChanged) => 1,
                Some(DueCause::HistoryChanged) => 2,
                Some(DueCause::VersionMoved) => 3,
                None => unreachable!(),
            };
            let kind = (
                cause,
                page.is_saved_lately(now),
                page.is_fresh(now),
                page.is_cut(versions),
                page.is_segmented(versions.segment()),
            );
            newest.insert(kind, page);
        }
        for page in newest.into_values() {
            few.insert(page.day(), page.clone());
        }

        DueAccount::new(account.clone(), few.into_values().collect())
    }
}
