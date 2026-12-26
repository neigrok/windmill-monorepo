use std::cmp::Reverse;

use product_journal::clock::EpochMillis;

use crate::answers::Refusal;
use crate::batch::{EchoBatch, EchoesWrite, Sweep};
use crate::echo_account::{EchoAccount, EchoesAnswer};
use crate::echo_page::{CutFrom, DueCause, EchoPage};
use crate::errors::StepError;
use crate::page_cut::PageCut;
use crate::reconcile::PagePassages;
use crate::verdicts::Curation;
use crate::versions::PipelineVersions;
use crate::work::Work;

// An account and the pages owed for it: all of them, or the few that `claim` could choose or has to wait for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueAccount {
    account: EchoAccount,
    owed: Vec<EchoPage>,
}

// The order in which an account's ready pages are taken. Within one turn the newest day goes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    Fresh,
    ToCut,
    // Only the versions moved. Judged between these cuts, a page would be judged again for each of them it echoes.
    OutdatedToCut,
    ToJudge,
    OutdatedToJudge,
}

impl DueAccount {
    pub fn new(account: EchoAccount, pages: Vec<EchoPage>) -> DueAccount {
        let owed = pages.into_iter().filter(|page| page.cause().is_some()).collect();

        DueAccount { account, owed }
    }

    // The one claim the worker makes next: of the account served longest ago, among those that have work to give.
    pub fn claim_first(
        accounts: Vec<DueAccount>,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> Option<Claim> {
        let mut line = accounts;
        line.sort_by(|due, other| {
            let own_place = (due.account.served_at(), due.account.account());
            own_place.cmp(&(other.account.served_at(), other.account.account()))
        });

        line.into_iter().find_map(|due| due.claim(versions, now))
    }

    // One claim an account at a time, so that no page is judged while the passages it is judged by are being cut.
    fn claim(&self, versions: &PipelineVersions, now: EpochMillis) -> Option<Claim> {
        let is_at_work = self.owed.iter().any(|page| page.is_claimed(now));
        if is_at_work || !self.account.may_be_served(now) {
            return None;
        }

        let may_look_back = self.account.may_look_back(now);
        let ready = self
            .owed
            .iter()
            .filter(|page| page.is_ready(now) && (may_look_back || page.is_saved_lately(now)));
        let (_, work, page) = ready
            .filter_map(|page| {
                let (turn, work) = self.turn(page, versions, now)?;
                Some((turn, work, page))
            })
            .min_by_key(|(turn, _, page)| (*turn, Reverse(page.day())))?;

        Claim::new(&self.account, page, work, now).ok()
    }

    // When a ready page is taken and for what, or none while it has to wait.
    fn turn(
        &self,
        page: &EchoPage,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> Option<(Turn, Work)> {
        let cause = page.cause()?;
        let is_cut = page.is_cut(versions);
        // One that is put off holds up nobody: once it is cut, it has the later pages looked at again.
        let is_all_cut = self.owed.iter().all(|page| page.is_cut(versions) || !page.is_ready(now));

        // A page whose own cut still stands buys no other.
        let is_segmented = page.is_segmented(versions.segment());
        let cut_alone = if is_segmented {
            Work::PlaceAlone
        } else {
            Work::CutAlone
        };
        let may_cut = is_segmented || self.account.may_cut_backlog(now);

        match cause {
            DueCause::Saved { .. } if page.is_fresh(now) => Some((Turn::Fresh, Work::Derive)),
            DueCause::HistoryChanged if is_cut => {
                is_all_cut.then_some((Turn::ToJudge, Work::Derive))
            }
            DueCause::Saved { .. } | DueCause::MatchChanged if is_cut => {
                Some((Turn::ToJudge, Work::Derive))
            }
            DueCause::Saved { .. } | DueCause::MatchChanged | DueCause::HistoryChanged => {
                may_cut.then_some((Turn::ToCut, cut_alone))
            }
            DueCause::VersionMoved if is_cut => Some((Turn::OutdatedToJudge, Work::Derive)),
            DueCause::VersionMoved => may_cut.then_some((Turn::OutdatedToCut, cut_alone)),
        }
    }
}

// One page's echoes in the making. It knows its page again by `until`, and the person's later word by `asked_under`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    account: EchoAccount,
    page: EchoPage,
    cause: DueCause,
    work: Work,
    until: EpochMillis,
    asked_under: Option<EchoesAnswer>,
}

impl Claim {
    // How many of the pages whose echoes point at a changed page get another look at once: the newest.
    pub const MOST_POINTING: usize = 20;

    // The page held, and its account charged for the work.
    pub fn new(
        account: &EchoAccount,
        page: &EchoPage,
        work: Work,
        now: EpochMillis,
    ) -> Result<Claim, StepError> {
        let Some(cause) = page.cause() else {
            return Err(StepError::NothingOwed { day: page.day() });
        };

        Ok(Claim {
            account: account.clone().serve(work, now),
            page: page.clone().claim(work, now)?,
            cause,
            work,
            until: now.plus_millis(EchoPage::LEASE_MILLIS),
            asked_under: account.answer(),
        })
    }

    // The claim before its next step, with both rows as they stand now.
    pub fn reloaded(self, account: EchoAccount, page: EchoPage) -> Claim {
        Claim {
            account,
            page,
            ..self
        }
    }

    pub fn account(&self) -> &EchoAccount {
        &self.account
    }

    pub fn page(&self) -> &EchoPage {
        &self.page
    }

    // Why the page was owed when it was claimed.
    pub fn cause(&self) -> DueCause {
        self.cause
    }

    pub fn work(&self) -> Work {
        self.work
    }

    // The two rows a new claim saves before any of its work is asked for.
    pub fn begin(&self) -> EchoBatch {
        let mut batch = EchoBatch::new();
        batch.save_account(self.account.clone());
        batch.save_page(self.page.clone());

        batch
    }

    // The page's passages of this cut stored, and those pages owed another look that `pointing` or a later day makes of them.
    pub fn cut(
        self,
        cut: &PageCut,
        passages: PagePassages,
        pointing: Vec<EchoPage>,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> Result<EchoBatch, StepError> {
        let day = self.page.day();
        if !self.account.is_on() {
            return Err(StepError::EchoesOff { day });
        }

        let segment = versions.segment().clone();
        let embed = passages.embed().clone();
        let cut_from = CutFrom::new(cut.body(), segment, embed);
        let cut_page = self.page.store_cut(self.until, cut_from, now)?;
        let page = match self.work {
            Work::Derive => cut_page,
            Work::CutAlone | Work::PlaceAlone => cut_page.release(now),
        };
        let account = if cut.is_paid() {
            self.account.with_paid_answer(now)
        } else {
            match self.work {
                Work::CutAlone => self.account.without_charge(self.work),
                Work::Derive | Work::PlaceAlone => self.account,
            }
        };

        // Its account goes with it, so that a no told since both were loaded refuses the whole.
        let mut batch = EchoBatch::new();
        batch.save_account(account.clone());
        batch.save_page(page);
        if passages.is_changed() {
            let mut newest = pointing;
            newest.sort_by_key(|page| Reverse(page.day()));
            newest.truncate(Claim::MOST_POINTING);
            for reopened in newest.into_iter().filter_map(|page| page.match_changed(now)) {
                batch.save_page(reopened);
            }
            batch.sweep(account.account(), Sweep::Later { day, now });
        }
        batch.replace_passages(account.account(), day, passages);

        Ok(batch)
    }

    // The page's echoes as the curator left them. A judgement is given back where neither this nor its cut asked anyone.
    pub fn judge(
        self,
        curation: Curation,
        is_cut_paid: bool,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> Result<EchoBatch, StepError> {
        let day = self.page.day();
        if !self.account.is_on() {
            return Err(StepError::EchoesOff { day });
        }

        let is_charged = is_cut_paid || curation.is_asked();
        let judged = self.page.judge(self.until, is_charged, versions, now)?;
        let account = if curation.is_asked() {
            self.account.with_paid_answer(now)
        } else if is_charged {
            self.account
        } else {
            self.account.without_charge(self.work)
        };

        let mut batch = EchoBatch::new();
        batch.save_account(account.clone());
        batch.save_page(judged);
        let curator = versions.judge().curator();
        let echoes = EchoesWrite::Curated { curation, curator };
        batch.write_echoes(account.account(), day, echoes);

        Ok(batch)
    }

    // What a refused call leaves. A page saved meanwhile is due already and stands, and its account is refused all the same.
    pub fn refuse(
        self,
        refusal: Refusal,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> EchoBatch {
        let day = self.page.day();
        let had_passages = self.page.cut().is_some();
        let mut account = self.account.clone().refuse(refusal, self.asked_under, now);
        let mut batch = EchoBatch::new();

        if let Ok(page) = self.page.refuse(self.until, refusal, versions, now) {
            if had_passages && page.cut().is_none() {
                batch.sweep(account.account(), Sweep::Later { day, now });
            }
            batch.save_page(page);
            if refusal == Refusal::Declined {
                batch.write_echoes(account.account(), day, EchoesWrite::Cleared);
            }
            if !refusal.is_charged() {
                account = account.without_charge(self.work);
            }
        }

        if account != self.account {
            batch.save_account(account);
        }

        batch
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use product_journal::day::Day;
    use product_journal::document::{Document, Source};

    use crate::echo_page::{BodyHash, Derivation, Settlement};
    use crate::ids::{AccountId, PassageId};
    use crate::passages::{Atoms, Passage};
    use crate::reconcile::{ReconciledPassages, StoredPassage};
    use crate::retrieval::Embedding;
    use crate::rules::SelectionRules;
    use crate::selection::PageSelection;
    use crate::versions::{EmbedVersion, SegmentVersion};
    use crate::work::{RecentJudgements, UnansweredCalls};

    use super::*;

    fn hour(number: u64) -> EpochMillis {
        EpochMillis::new(number * 60 * 60 * 1_000)
    }

    // Long after every page here was saved.
    fn now() -> EpochMillis {
        hour(1_000)
    }

    fn versions() -> PipelineVersions {
        PipelineVersions::served(EmbedVersion::new("served"), &SelectionRules::SHIPPED)
    }

    fn turned_on(name: &str, served_at: EpochMillis) -> EchoAccount {
        let account = EchoAccount::first(AccountId::new(name));
        let answered = account.hear(EchoesAnswer::new(true, hour(0))).unwrap();
        answered.serve(Work::PlaceAlone, served_at)
    }

    fn day(number: u32) -> Day {
        Day::new(&format!("2026-10-{number:02}")).unwrap()
    }

    // A page of October saved in the first hour, and owed since for this reason.
    fn page(number: u32, cause: DueCause) -> EchoPage {
        let document = Document::new("Big task".to_owned(), Source::Typed);
        let first = EchoPage::first(AccountId::new("John Doe"), day(number), &document, hour(0));
        let ready_at = hour(1);

        EchoPage::held(
            first.account().clone(),
            first.day(),
            *first.content(),
            Derivation::Due { ready_at, cause },
            first.version(),
        )
    }

    fn cut_from(segment: SegmentVersion, embed: &str) -> CutFrom {
        CutFrom::new(BodyHash::new("Big task"), segment, EmbedVersion::new(embed))
    }

    fn cut(page: EchoPage) -> EchoPage {
        let cut = cut_from(SegmentVersion::served(), "served");
        page.with_record(
            Some(cut),
            None,
            RecentJudgements::default(),
            0,
            UnansweredCalls::default(),
        )
    }

    fn saved_early() -> DueCause {
        DueCause::Saved { opened_bytes: 8 }
    }

    fn settled(number: u32) -> EchoPage {
        let page = cut(page(number, saved_early())).claim(Work::Derive, hour(1)).unwrap();
        let until = page.claimed_until().unwrap();
        page.judge(until, true, &versions(), hour(1)).unwrap()
    }

    fn passages(stored: &[StoredPassage], text: &str) -> PagePassages {
        let fresh = vec![Passage::new(0, text.to_owned())];
        let reconciled = ReconciledPassages::new(stored, fresh, &EmbedVersion::new("served"));
        let asked = reconciled.unplaced().len();
        reconciled.place(vec![Embedding::new(vec![1.0]).unwrap(); asked]).unwrap()
    }

    // What a page that says "Big task" is cut into, for which nobody is asked.
    fn whole_cut() -> PageCut {
        let page = page(1, saved_early());
        PageCut::free(&page, &Atoms::new("Big task"), &[], versions().segment()).unwrap()
    }

    fn no_echoes() -> Curation {
        let selection = PageSelection::new(&[], &[], &HashSet::new(), &SelectionRules::SHIPPED, 0);
        Curation::new(&selection, None, &[])
    }

    fn stored(text: &str) -> StoredPassage {
        StoredPassage::new(
            PassageId::new(11),
            Passage::new(0, text.to_owned()),
            Embedding::new(vec![1.0]).unwrap(),
            EmbedVersion::new("served"),
        )
    }

    // What John Doe's account is given next of these pages.
    fn claimed(pages: &[EchoPage]) -> Option<(String, Work)> {
        let account = turned_on("John Doe", hour(0));
        claimed_by(account, pages)
    }

    fn claimed_by(account: EchoAccount, pages: &[EchoPage]) -> Option<(String, Work)> {
        let due = DueAccount::new(account, pages.to_vec());
        let claim = DueAccount::claim_first(vec![due], &versions(), now())?;
        Some((claim.page().day().text(), claim.work()))
    }

    fn claim(page: EchoPage) -> Claim {
        let due = DueAccount::new(turned_on("John Doe", hour(0)), vec![page]);
        DueAccount::claim_first(vec![due], &versions(), now()).unwrap()
    }

    // The pages in the order they are given out, each as if it were settled once it was.
    fn order(pages: Vec<EchoPage>) -> Vec<(String, Work)> {
        let mut waiting = pages;
        let mut order = Vec::new();
        while let Some((day, work)) = claimed(&waiting) {
            waiting.retain(|page| page.day().text() != day);
            order.push((day, work));
        }

        order
    }

    #[test]
    fn what_was_saved_lately_goes_first_then_every_cut_then_judgements_and_the_newest_day_of_each()
    {
        let document = Document::new("Small task".to_owned(), Source::Typed);
        let saved_today = |number: u32| {
            let page = cut(page(number, saved_early()));
            page.save(&document, hour(999)).unwrap()
        };
        let outdated = |number: u32| page(number, DueCause::VersionMoved);

        let order = order(vec![
            cut(outdated(12)),
            outdated(11),
            cut(page(1, saved_early())),
            cut(page(3, DueCause::MatchChanged)),
            cut(page(2, saved_early())),
            page(5, saved_early()),
            page(6, DueCause::MatchChanged),
            page(4, DueCause::HistoryChanged),
            saved_today(7),
            saved_today(8),
        ]);

        let expected = [
            (8, Work::Derive),
            (7, Work::Derive),
            (6, Work::CutAlone),
            (5, Work::CutAlone),
            (4, Work::CutAlone),
            (11, Work::CutAlone),
            (3, Work::Derive),
            (2, Work::Derive),
            (1, Work::Derive),
            (12, Work::Derive),
        ];
        assert_eq!(
            order,
            expected.map(|(number, work)| (day(number).text(), work))
        );
    }

    #[test]
    fn a_page_due_for_its_history_alone_waits_for_the_cuts_that_can_be_made_now() {
        let later = cut(page(9, DueCause::HistoryChanged));
        let uncut = page(1, saved_early());
        let judged_next = Some((day(9).text(), Work::Derive));

        assert_eq!(
            claimed(&[later.clone(), uncut.clone()]),
            Some((day(1).text(), Work::CutAlone))
        );
        assert_eq!(claimed(&[later.clone(), cut(uncut.clone())]), judged_next);

        let earlier = EpochMillis::new(now().millis() - 1);
        let put_off = uncut.claim(Work::CutAlone, earlier).unwrap().refuse(
            earlier.plus_millis(EchoPage::LEASE_MILLIS),
            Refusal::NoAnswer,
            &versions(),
            earlier,
        );
        assert_eq!(claimed(&[later, put_off.unwrap()]), judged_next);
    }

    #[test]
    fn a_page_due_for_its_history_waits_on_where_the_cuts_of_the_month_are_spent() {
        let spent = (0..100).fold(turned_on("John Doe", hour(0)), |account, _| {
            account.serve(Work::CutAlone, now())
        });
        let later = cut(page(9, DueCause::HistoryChanged));

        assert_eq!(claimed_by(spent, &[later, page(1, saved_early())]), None);
    }

    #[test]
    fn a_page_without_an_answer_goes_before_a_backlog_for_a_second_day() {
        let document = Document::new("Small task".to_owned(), Source::Typed);
        let saved_yesterday = page(2, saved_early()).save(&document, hour(970)).unwrap();
        let claimed_then = saved_yesterday.clone().claim(Work::Derive, hour(971)).unwrap();
        let until = claimed_then.claimed_until().unwrap();
        let silent = claimed_then.refuse(until, Refusal::NoAnswer, &versions(), hour(971)).unwrap();
        let newer = page(5, saved_early());

        assert_eq!(
            claimed(&[newer.clone(), saved_yesterday]),
            Some((day(5).text(), Work::CutAlone))
        );
        assert_eq!(
            claimed(&[newer, silent]),
            Some((day(2).text(), Work::Derive))
        );
    }

    #[test]
    fn a_page_due_for_its_history_waits_for_those_a_version_left_uncut_as_well() {
        let later = cut(page(9, DueCause::HistoryChanged));
        let outdated = page(1, DueCause::VersionMoved);

        assert_eq!(
            claimed(&[later.clone(), outdated.clone()]),
            Some((day(1).text(), Work::CutAlone))
        );
        assert_eq!(
            claimed(&[later, cut(outdated)]),
            Some((day(9).text(), Work::Derive))
        );
    }

    #[test]
    fn once_120_judgements_of_a_day_are_spent_only_a_page_saved_in_it_is_served() {
        let spent = (0..120).fold(turned_on("John Doe", hour(0)), |account, _| {
            account.serve(Work::Derive, now())
        });
        let next = |page: EchoPage| claimed_by(spent.clone(), &[page]);

        let document = Document::new("Small task".to_owned(), Source::Typed);
        let saved_today = page(2, saved_early()).save(&document, hour(999)).unwrap();
        assert_eq!(next(page(1, saved_early())), None);
        assert_eq!(next(cut(page(1, DueCause::MatchChanged))), None);
        assert_eq!(next(saved_today), Some((day(2).text(), Work::Derive)));
    }

    #[test]
    fn a_page_that_needs_no_segmenter_is_placed_without_a_cut_of_the_month() {
        let spent = (0..100).fold(turned_on("John Doe", hour(0)), |account, _| {
            account.serve(Work::CutAlone, now())
        });
        let next = |page: EchoPage| claimed_by(spent.clone(), &[page]);

        let embedder_moved = page(1, saved_early()).with_record(
            Some(cut_from(SegmentVersion::served(), "older")),
            None,
            RecentJudgements::default(),
            0,
            UnansweredCalls::default(),
        );
        assert_eq!(
            next(embedder_moved),
            Some((day(1).text(), Work::PlaceAlone))
        );

        let segmenter_moved = page(3, DueCause::VersionMoved).with_record(
            Some(cut_from(SegmentVersion::new("older"), "served")),
            None,
            RecentJudgements::default(),
            0,
            UnansweredCalls::default(),
        );
        assert_eq!(next(segmenter_moved.clone()), None);
        assert_eq!(next(page(4, saved_early())), None);
        assert_eq!(
            claimed(&[segmenter_moved]),
            Some((day(3).text(), Work::CutAlone))
        );
    }

    #[test]
    fn an_account_has_one_page_at_work_at_a_time() {
        let at_work = cut(page(1, saved_early())).claim(Work::Derive, now()).unwrap();
        let lapsed = cut(page(1, saved_early())).claim(Work::Derive, hour(900)).unwrap();
        let waiting = cut(page(2, saved_early()));

        assert_eq!(claimed(&[at_work, waiting.clone()]), None);
        assert_eq!(
            claimed(&[lapsed, waiting]),
            Some((day(2).text(), Work::Derive))
        );
    }

    #[test]
    fn the_account_that_has_waited_longest_and_has_work_is_served() {
        let due = |name: &str, served_at: u64, pages: Vec<EchoPage>| {
            DueAccount::new(turned_on(name, hour(served_at)), pages)
        };
        let ready = cut(page(1, saved_early()));
        let accounts = vec![
            due("Adam Roe", 7, vec![ready.clone()]),
            due("John Doe", 5, vec![ready.clone()]),
            due("Ann Lee", 5, vec![ready.clone()]),
            due("Max Fox", 3, vec![settled(2)]),
            DueAccount::new(EchoAccount::first(AccountId::new("Unasked")), vec![ready]),
        ];

        let claim = DueAccount::claim_first(accounts, &versions(), now()).unwrap();

        assert_eq!(claim.account().account().as_str(), "Ann Lee");
        assert_eq!(claim.account().served_at(), now());
        assert_eq!(DueAccount::claim_first(vec![], &versions(), now()), None);
    }

    #[test]
    fn a_claim_saves_its_page_and_what_it_spends_before_it_asks() {
        let batch = claim(cut(page(1, saved_early()))).begin();

        let pages: Vec<bool> = batch.pages().values().map(|page| page.is_claimed(now())).collect();
        let accounts: Vec<usize> =
            batch.accounts().values().map(|account| account.judged().times().len()).collect();
        assert_eq!((pages, accounts), (vec![true], vec![1]));
    }

    #[test]
    fn a_cut_that_changed_a_page_reopens_the_twenty_newest_that_point_at_it_and_the_later_days() {
        let claim = claim(page(1, saved_early()));
        let pointing: Vec<EchoPage> = (2..=25).map(settled).collect();

        let batch = claim
            .cut(
                &whole_cut(),
                passages(&[stored("Small task")], "Big task"),
                pointing,
                &versions(),
                now(),
            )
            .unwrap();

        let reopened: Vec<(String, Option<DueCause>)> =
            batch.pages().values().map(|page| (page.day().text(), page.cause())).collect();
        let expected = [(1, saved_early())]
            .into_iter()
            .chain((6..=25).map(|number| (number, DueCause::MatchChanged)));
        assert_eq!(
            reopened,
            expected.map(|(number, cause)| (day(number).text(), Some(cause))).collect::<Vec<_>>()
        );

        let later = Sweep::Later {
            day: day(1),
            now: now(),
        };
        assert_eq!(batch.sweeps().values().collect::<Vec<_>>(), [&later]);
        assert_eq!(later.apply(settled(1)), None);
        assert_eq!(later.apply(settled(2)), settled(2).history_changed(now()));

        let texts: Vec<&str> = batch
            .passages()
            .values()
            .flat_map(PagePassages::passages)
            .map(|passage| passage.passage().text())
            .collect();
        assert_eq!(texts, ["Big task"]);
    }

    #[test]
    fn a_cut_that_left_the_passages_as_they_were_reopens_nothing() {
        let claim = claim(page(1, saved_early()));

        let batch = claim
            .cut(
                &whole_cut(),
                passages(&[stored("Big task")], "Big task"),
                vec![settled(2)],
                &versions(),
                now(),
            )
            .unwrap();

        assert_eq!(batch.pages().len(), 1);
        assert_eq!(batch.passages().len(), 1);
        assert_eq!(batch.sweeps().len(), 0);
    }

    #[test]
    fn a_page_cut_alone_is_handed_back_and_one_to_derive_stays_claimed() {
        let state_after_cut = |page: EchoPage| {
            let claim = claim(page);
            let work = claim.work();
            let placed = passages(&[], "Big task");
            let batch = claim.cut(&whole_cut(), placed, vec![], &versions(), now()).unwrap();
            let page = batch.pages().values().next().unwrap().clone();
            (
                work,
                page.is_claimed(now()),
                page.is_cut(&versions()),
                page.is_ready(now()),
            )
        };
        let document = Document::new("Big task".to_owned(), Source::Typed);
        let lately = EchoPage::first(AccountId::new("John Doe"), day(2), &document, hour(990));

        assert_eq!(
            state_after_cut(page(1, saved_early())),
            (Work::CutAlone, false, true, true)
        );
        assert_eq!(state_after_cut(lately), (Work::Derive, true, true, false));
    }

    #[test]
    fn a_page_cut_alone_spends_a_cut_of_the_month_where_the_segmenter_was_asked() {
        let two_tasks = "Big task. Small task.";
        let document = Document::new(two_tasks.to_owned(), Source::Typed);
        let longer = page(1, saved_early()).save(&document, hour(1)).unwrap();
        let paid_cut = PageCut::paid(&Atoms::new(two_tasks), &[1, 2]).unwrap();
        let cuts_after = |page: EchoPage, cut: &PageCut| {
            let claim = claim(page);
            let work = claim.work();
            let charged = claim.account().cuts().count();
            let placed = passages(&[], "Big task");
            let batch = claim.cut(cut, placed, vec![], &versions(), now()).unwrap();
            let left = batch.accounts().values().map(|account| account.cuts().count());
            (work, charged, left.collect::<Vec<_>>())
        };

        assert_eq!(cuts_after(longer, &paid_cut), (Work::CutAlone, 1, vec![1]));
        assert_eq!(
            cuts_after(page(1, saved_early()), &whole_cut()),
            (Work::CutAlone, 1, vec![0])
        );
    }

    #[test]
    fn a_page_at_work_when_the_person_says_no_stores_nothing() {
        let no = EchoesAnswer::new(false, now());
        let off = |claim: Claim| {
            let account = claim.account().clone().hear(no).unwrap();
            let page = claim.page().clone();
            claim.reloaded(account, page)
        };
        let refused = Err(StepError::EchoesOff { day: day(1) });

        let to_cut = off(claim(page(1, saved_early())));
        let placed = passages(&[], "Big task");
        let stored = to_cut.cut(&whole_cut(), placed, vec![], &versions(), now());
        assert_eq!(stored, refused);

        let to_judge = off(claim(cut(page(1, saved_early()))));
        assert_eq!(
            to_judge.judge(no_echoes(), false, &versions(), now()),
            refused
        );
    }

    #[test]
    fn a_judgement_settles_the_page_and_stores_its_echoes() {
        let curation = no_echoes();

        let versions = versions();
        let batch = claim(cut(page(1, saved_early())))
            .judge(curation.clone(), false, &versions, now())
            .unwrap();

        let states: Vec<Derivation> = batch.pages().values().map(EchoPage::derivation).collect();
        assert_eq!(states, [Derivation::Settled(Settlement::Derived)]);
        let echoes: Vec<&EchoesWrite> = batch.echoes().values().collect();
        let curator = versions.judge().curator();
        assert_eq!(echoes, [&EchoesWrite::Curated { curation, curator }]);
    }

    #[test]
    fn a_judgement_that_asked_nobody_and_whose_cut_was_free_is_given_back() {
        let counted_after = |is_cut_paid: bool| {
            let claim = claim(cut(page(1, saved_early())));
            let batch = claim.judge(no_echoes(), is_cut_paid, &versions(), now()).unwrap();
            let account = batch.accounts().values().next().unwrap();
            let page = batch.pages().values().next().unwrap();
            [account.judged().times().len(), page.judged().times().len()]
        };

        assert_eq!(counted_after(false), [0, 0]);
        assert_eq!(counted_after(true), [1, 1]);
    }

    #[test]
    fn a_page_the_model_declined_loses_its_echoes() {
        let echoes_after = |refusal: Refusal| {
            let batch = claim(cut(page(1, saved_early()))).refuse(refusal, &versions(), now());
            batch.echoes().values().cloned().collect::<Vec<EchoesWrite>>()
        };

        assert_eq!(echoes_after(Refusal::Declined), [EchoesWrite::Cleared]);
        assert_eq!(echoes_after(Refusal::Unusable), []);
    }

    // A page that says "Small task" now, and was cut when it said "Big task".
    fn edited() -> EchoPage {
        let document = Document::new("Small task".to_owned(), Source::Typed);
        cut(page(1, saved_early())).save(&document, hour(2)).unwrap()
    }

    fn later() -> Sweep {
        Sweep::Later {
            day: day(1),
            now: now(),
        }
    }

    #[test]
    fn a_page_the_model_declined_keeps_no_passage_of_what_it_said_before() {
        let refused = |page: EchoPage| {
            let batch = claim(page).refuse(Refusal::Declined, &versions(), now());
            let pages =
                batch.pages().values().map(|page| (page.derivation(), page.cut().is_some()));
            let sweeps = batch.sweeps().values().cloned();
            (pages.collect::<Vec<_>>(), sweeps.collect::<Vec<_>>())
        };
        let declined = Derivation::Settled(Settlement::Declined);

        assert_eq!(refused(edited()), (vec![(declined, false)], vec![later()]));
        // Of the body it still has it keeps them.
        let as_it_was = cut(page(1, saved_early()));
        assert_eq!(refused(as_it_was), (vec![(declined, true)], vec![]));

        // One that finds Echoes off leaves none in the whole account.
        let off = claim(edited()).refuse(Refusal::EchoesOff, &versions(), now());
        assert_eq!(
            off.sweeps().values().collect::<Vec<_>>(),
            [&Sweep::EchoesOff]
        );
    }

    #[test]
    fn a_page_on_its_way_to_rest_keeps_no_passage_of_what_it_said_before() {
        let mut page = edited();
        let mut ends = Vec::new();
        for _ in 0..EchoPage::MAX_ATTEMPTS {
            let at = page.ready_at().unwrap().max(now());
            let account = turned_on("John Doe", hour(0));
            let claim = Claim::new(&account, &page, Work::Derive, at).unwrap();
            let batch = claim.refuse(Refusal::Unusable, &versions(), at);

            page = batch.pages().values().next().cloned().unwrap();
            let sweeps: Vec<Sweep> = batch.sweeps().values().cloned().collect();
            ends.push((page.cut().is_some(), sweeps));
        }

        // They go at its first failure, and later days are looked at again once.
        assert_eq!(ends[0], (false, vec![later()]));
        assert_eq!(ends[1..], vec![(false, vec![]); 5]);
        assert_eq!(page.derivation(), Derivation::Resting);
    }

    #[test]
    fn a_refused_claim_counts_only_a_call_that_was_made() {
        let judged_after = |refusal: Refusal| {
            let claim = claim(cut(page(1, saved_early())));
            let held = claim.account().clone();
            let batch = claim.refuse(refusal, &versions(), now());
            let account = batch.accounts().values().next().cloned().unwrap_or(held);
            account.judged().times().len()
        };

        assert_eq!(judged_after(Refusal::NoAnswer), 1);
        assert_eq!(judged_after(Refusal::ServiceUnavailable), 0);
    }

    #[test]
    fn a_claim_told_that_echoes_is_off_turns_it_off_unless_the_person_answered_since() {
        let is_on_after = |claim: Claim| {
            let batch = claim.refuse(Refusal::EchoesOff, &versions(), now());
            let account = batch.accounts().values().next().cloned().unwrap();
            account.answer().map(|answer| answer.is_on())
        };

        let claim = claim(cut(page(1, saved_early())));
        let answered = claim.account().clone().hear(EchoesAnswer::new(true, now())).unwrap();
        let answered_since = claim.clone().reloaded(answered, claim.page().clone());

        assert_eq!(is_on_after(claim), Some(false));
        assert_eq!(is_on_after(answered_since), Some(true));
    }

    #[test]
    fn a_late_refusal_holds_the_account_back_and_leaves_the_page_that_was_saved() {
        let document = Document::new("Small task".to_owned(), Source::Typed);
        let claim = claim(cut(page(1, saved_early())));
        let saved = claim.page().clone().save(&document, now()).unwrap();
        let account = claim.account().clone();

        let reloaded = claim.reloaded(account, saved);
        let batch = reloaded.refuse(Refusal::SubjectExhausted, &versions(), now());

        let accounts: Vec<(bool, usize)> = batch
            .accounts()
            .values()
            .map(|account| (account.may_be_served(now()), account.judged().times().len()))
            .collect();
        assert_eq!(accounts, [(false, 1)]);
        assert_eq!(batch.pages().len(), 0);
    }
}
