use std::collections::{BTreeMap, BTreeSet};

use product_journal::clock::EpochMillis;
use product_journal::day::Day;
use product_journal::document::Document;

use crate::batch::{EchoBatch, PageLocks, Sweep};
use crate::echo_account::EchoAccount;
use crate::echo_page::EchoPage;
use crate::ids::AccountId;

// What one admission did to an account's pages: each it changed as it stands now, and the days it forgot the older versions of.
#[derive(Clone, Debug, PartialEq)]
pub struct PageSaves {
    account: AccountId,
    now: EpochMillis,
    documents: BTreeMap<Day, Document>,
    // Days of a delete. Where it met another device's words the page may stand as it was.
    forgotten: BTreeSet<Day>,
}

impl PageSaves {
    pub fn new(
        account: AccountId,
        now: EpochMillis,
        documents: BTreeMap<Day, Document>,
        forgotten: BTreeSet<Day>,
    ) -> PageSaves {
        PageSaves {
            account,
            now,
            documents,
            forgotten,
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    // The pages `follow` decides on, and all from the first deleted one: another look may be owed for each.
    pub fn locks(&self) -> PageLocks {
        let days: BTreeSet<Day> = self.documents.keys().chain(&self.forgotten).copied().collect();
        let first_deleted = days.iter().copied().find(|day| self.is_deleted(*day));

        PageLocks::new(days, first_deleted)
    }

    // What Echoes makes of them, given the account and the pages it holds.
    pub fn follow(&self, account: Option<&EchoAccount>, held: Vec<EchoPage>) -> EchoBatch {
        let is_on = account.is_some_and(EchoAccount::is_on);
        let held: BTreeMap<Day, EchoPage> =
            held.into_iter().map(|page| (page.day(), page)).collect();

        let mut batch = EchoBatch::new();
        let mut first_forgotten = None;
        for day in self.locks().days() {
            let document = self.documents.get(day);
            let Some(stood) = held.get(day) else {
                if let Some(document) = document {
                    let account = self.account.clone();
                    batch.save_page(EchoPage::first(account, *day, document, self.now));
                }
                continue;
            };

            let saved = document.and_then(|document| stood.clone().save(document, self.now));
            let page = saved.unwrap_or_else(|| stood.clone());
            let is_deleted = self.is_deleted(*day);

            // What was deleted goes at once, and what was edited out once the page is cut again, for which Echoes has to be on.
            let page = if page.has_older_passages() && (is_deleted || !is_on) {
                page.without_passages()
            } else {
                page
            };
            if is_deleted {
                batch.forget_dismissals(&self.account, *day);
            }
            if is_deleted && stood.cut().is_some() && page.cut().is_none() {
                first_forgotten = first_forgotten.or(Some(*day));
            }

            if page != *stood {
                batch.save_page(page);
            }
        }

        if let Some(day) = first_forgotten {
            batch.sweep(&self.account, Sweep::Later { day, now: self.now });
        }
        batch
    }

    fn is_deleted(&self, day: Day) -> bool {
        let is_blank = self.documents.get(&day).is_some_and(|document| !document.has_writing());

        is_blank || self.forgotten.contains(&day)
    }
}

#[cfg(test)]
mod tests {
    use product_journal::document::Source;

    use crate::batch::Sweep;
    use crate::echo_account::EchoesAnswer;
    use crate::echo_page::{BodyHash, CutFrom};
    use crate::versions::{EmbedVersion, SegmentVersion};
    use crate::work::{RecentJudgements, UnansweredCalls};

    use super::*;

    fn now() -> EpochMillis {
        EpochMillis::new(1_000_000)
    }

    fn day(number: u32) -> Day {
        Day::new(&format!("2026-10-{number:02}")).unwrap()
    }

    fn typed(body: &str) -> Document {
        Document::new(body.to_owned(), Source::Typed)
    }

    // A page that says one thing, and whose passages were cut when it said another.
    fn page(number: u32, body: &str, cut_from: Option<&str>) -> EchoPage {
        let account = AccountId::new("John Doe");
        let first = EchoPage::first(account, day(number), &typed(body), EpochMillis::new(0));
        let cut = cut_from.map(|body| {
            CutFrom::new(
                BodyHash::new(body),
                SegmentVersion::new("segment"),
                EmbedVersion::new("embed"),
            )
        });

        first.with_record(
            cut,
            None,
            RecentJudgements::default(),
            0,
            UnansweredCalls::default(),
        )
    }

    fn account(is_on: bool) -> EchoAccount {
        let first = EchoAccount::first(AccountId::new("John Doe"));
        first.hear(EchoesAnswer::new(is_on, EpochMillis::new(0))).unwrap()
    }

    // Each page saved and whether it is still cut, the day after which all are looked at again, and the days whose dismissals go.
    type Followed = (Vec<(Day, bool)>, Vec<Sweep>, Vec<Day>);

    fn followed(
        is_on: bool,
        held: &[EchoPage],
        documents: &[(u32, &str)],
        forgotten: &[u32],
    ) -> Followed {
        let documents = documents.iter().map(|(number, body)| (day(*number), typed(body)));
        let forgotten = forgotten.iter().map(|number| day(*number));
        let saves = PageSaves::new(
            AccountId::new("John Doe"),
            now(),
            documents.collect(),
            forgotten.collect(),
        );

        let batch = saves.follow(Some(&account(is_on)), held.to_vec());

        let pages = batch.pages().values().map(|page| (page.day(), page.cut().is_some()));
        let dismissals = batch.forgotten_dismissals().iter().map(|(_, day)| *day);
        (
            pages.collect(),
            batch.sweeps().values().cloned().collect(),
            dismissals.collect(),
        )
    }

    fn after(number: u32) -> Vec<Sweep> {
        vec![Sweep::Later {
            day: day(number),
            now: now(),
        }]
    }

    #[test]
    fn a_delete_takes_every_passage_that_may_say_what_the_page_no_longer_does() {
        let deleted =
            |held: EchoPage, documents: &[(u32, &str)]| followed(true, &[held], documents, &[2]);

        let alone = deleted(page(2, "Big task", Some("Big task")), &[(2, "")]);
        assert_eq!(alone, (vec![(day(2), false)], after(2), vec![day(2)]));

        // Another device had added words, and they stay.
        let beside_an_edit = deleted(
            page(2, "Big task. Small task", Some("Big task")),
            &[(2, "Small task")],
        );
        assert_eq!(
            beside_an_edit,
            (vec![(day(2), false)], after(2), vec![day(2)])
        );

        // It had replaced every word, so the delete changes no record.
        let over_other_words = deleted(page(2, "Small task", Some("Big task")), &[]);
        assert_eq!(
            over_other_words,
            (vec![(day(2), false)], after(2), vec![day(2)])
        );

        let once_cut_again = deleted(page(2, "Small task", Some("Small task")), &[]);
        assert_eq!(once_cut_again, (vec![], vec![], vec![day(2)]));
    }

    #[test]
    fn what_was_edited_out_waits_for_the_next_cut_only_while_echoes_is_on() {
        let edited = |is_on: bool| {
            let held = [page(2, "Big task", Some("Big task"))];
            followed(is_on, &held, &[(2, "Small task")], &[])
        };

        assert_eq!(edited(true), (vec![(day(2), true)], vec![], vec![]));
        assert_eq!(edited(false), (vec![(day(2), false)], vec![], vec![]));
    }

    #[test]
    fn of_several_pages_the_first_that_lost_passages_has_the_later_days_looked_at_again() {
        let held = [
            page(1, "Never cut", None),
            page(2, "Big task", Some("Big task")),
            page(3, "Small task", Some("Small task")),
            page(4, "Old task", Some("Old task")),
        ];

        let documents = [(1, ""), (2, "Big task"), (3, ""), (4, " "), (5, "New task")];
        let several = followed(true, &held, &documents, &[1, 3, 4]);

        // The second page was only rated, so nothing of it moves.
        let saved = vec![
            (day(1), false),
            (day(3), false),
            (day(4), false),
            (day(5), false),
        ];
        assert_eq!(several, (saved, after(3), vec![day(1), day(3), day(4)]));
    }

    #[test]
    fn a_save_that_deletes_nothing_holds_its_own_pages_alone() {
        let locks = |documents: &[(u32, &str)], forgotten: &[u32]| {
            let documents = documents.iter().map(|(number, body)| (day(*number), typed(body)));
            let forgotten = forgotten.iter().map(|number| day(*number));
            let account = AccountId::new("John Doe");
            PageSaves::new(account, now(), documents.collect(), forgotten.collect()).locks()
        };

        let edits = locks(&[(2, "Big task"), (8, "Small task")], &[]);
        let deletes = locks(&[(2, "Big task"), (8, "")], &[5]);

        assert_eq!(edits, PageLocks::new([day(2), day(8)].into(), None));
        assert_eq!(
            deletes,
            PageLocks::new([day(2), day(5), day(8)].into(), Some(day(5)))
        );
    }
}
