use product_journal::clock::EpochMillis;
use product_journal::day::Month;

use crate::answers::Refusal;
use crate::ids::{AccountId, Version};
use crate::work::{RecentJudgements, Work};

// The person's answer about Echoes as the platform last told it. It schedules, and allows no call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EchoesAnswer {
    is_on: bool,
    answered_at: EpochMillis,
}

impl EchoesAnswer {
    pub fn new(is_on: bool, answered_at: EpochMillis) -> EchoesAnswer {
        EchoesAnswer { is_on, answered_at }
    }

    pub fn is_on(&self) -> bool {
        self.is_on
    }

    pub fn answered_at(&self) -> EpochMillis {
        self.answered_at
    }
}

// How many pages of a backlog were cut in one month, which is what the AI service's budget for an account runs by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BacklogCuts {
    month: Month,
    count: u32,
}

impl BacklogCuts {
    pub fn new(month: Month, count: u32) -> BacklogCuts {
        BacklogCuts { month, count }
    }

    pub fn month(&self) -> Month {
        self.month
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    // One more in this month. A count of an earlier month is none of this one's.
    pub fn with_one_in(self, month: Month) -> BacklogCuts {
        BacklogCuts {
            month,
            count: self.count_in(month) + 1,
        }
    }

    pub fn without_last(self) -> BacklogCuts {
        BacklogCuts {
            count: self.count.saturating_sub(1),
            ..self
        }
    }

    pub fn count_in(&self, month: Month) -> u32 {
        if self.month == month { self.count } else { 0 }
    }
}

// An account as Echoes knows it: whether it may be served, and what it has spent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoAccount {
    account: AccountId,
    answer: Option<EchoesAnswer>,
    held_until: EpochMillis,
    served_at: EpochMillis,
    paid_at: EpochMillis,
    judged: RecentJudgements<{ EchoAccount::JUDGED_A_DAY }>,
    cuts: BacklogCuts,
    version: Version,
}

impl EchoAccount {
    pub const JUDGED_A_DAY: usize = 160;
    // So many of a day's judgements only a page saved in the last day may use, or an old page's edit would keep today's waiting.
    pub const KEPT_FOR_LATE_SAVES: usize = 40;
    pub const BACKLOG_CUTS_A_MONTH: u32 = 100;
    pub const EXHAUSTED_MILLIS: u64 = 6 * 60 * 60 * 1_000;
    pub const BUSY_MILLIS: u64 = 60 * 1_000;

    // An account that has not answered and was never served.
    pub fn first(account: AccountId) -> EchoAccount {
        EchoAccount::held(
            account,
            None,
            EpochMillis::new(0),
            EpochMillis::new(0),
            RecentJudgements::default(),
            BacklogCuts::new(Month::new(0), 0),
            Version::UNSTORED,
        )
    }

    // An account as its row holds it, beside the time of its last paid answer.
    pub fn held(
        account: AccountId,
        answer: Option<EchoesAnswer>,
        held_until: EpochMillis,
        served_at: EpochMillis,
        judged: RecentJudgements<{ EchoAccount::JUDGED_A_DAY }>,
        cuts: BacklogCuts,
        version: Version,
    ) -> EchoAccount {
        EchoAccount {
            account,
            answer,
            held_until,
            served_at,
            paid_at: EpochMillis::new(0),
            judged,
            cuts,
            version,
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn answer(&self) -> Option<EchoesAnswer> {
        self.answer
    }

    // Whether the person said yes. One who was never asked did not.
    pub fn is_on(&self) -> bool {
        self.answer.is_some_and(|answer| answer.is_on)
    }

    pub fn held_until(&self) -> EpochMillis {
        self.held_until
    }

    // When it was last given a claim. The worker serves next whoever has waited longest.
    pub fn served_at(&self) -> EpochMillis {
        self.served_at
    }

    // When a call paid for from it was last answered.
    pub fn paid_at(&self) -> EpochMillis {
        self.paid_at
    }

    pub fn judged(&self) -> &RecentJudgements<{ EchoAccount::JUDGED_A_DAY }> {
        &self.judged
    }

    pub fn cuts(&self) -> BacklogCuts {
        self.cuts
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn may_be_served(&self, now: EpochMillis) -> bool {
        self.is_on() && self.held_until <= now && self.judged.has_room_at() <= now
    }

    // Whether it may be served for a page that was not saved in the last day.
    pub fn may_look_back(&self, now: EpochMillis) -> bool {
        let judged_count = self.judged.count_in_last_day(now);

        judged_count < EchoAccount::JUDGED_A_DAY - EchoAccount::KEPT_FOR_LATE_SAVES
    }

    pub fn may_cut_backlog(&self, now: EpochMillis) -> bool {
        self.cuts.count_in(now.month()) < EchoAccount::BACKLOG_CUTS_A_MONTH
    }

    // Whether neither a refusal nor a limit of its own keeps any page of it waiting.
    pub fn is_unhindered(&self, now: EpochMillis) -> bool {
        self.may_be_served(now) && self.may_look_back(now) && self.may_cut_backlog(now)
    }

    // Whether no paid call for it was answered since then, so that a limit it reached is no reason to wait. A refusal still is.
    pub fn is_unanswered_since(&self, then: EpochMillis, now: EpochMillis) -> bool {
        self.paid_at < then && self.held_until <= now
    }

    // The account after the person's answer, or none where that is not later than the one held.
    pub fn hear(self, answer: EchoesAnswer) -> Option<EchoAccount> {
        let is_later = self.answer.is_none_or(|held| held.answered_at < answer.answered_at);

        is_later.then_some(EchoAccount {
            answer: Some(answer),
            ..self
        })
    }

    // The account with the work of one claim counted, before any of it is asked for.
    pub fn serve(self, work: Work, now: EpochMillis) -> EchoAccount {
        let served = EchoAccount {
            served_at: now,
            ..self
        };

        match work {
            Work::Derive => EchoAccount {
                judged: served.judged.with_begun(now),
                ..served
            },
            Work::CutAlone => EchoAccount {
                cuts: served.cuts.with_one_in(now.month()),
                ..served
            },
            Work::PlaceAlone => served,
        }
    }

    pub fn with_paid_answer(self, paid_at: EpochMillis) -> EchoAccount {
        EchoAccount { paid_at, ..self }
    }

    // The account without what its last claim counted, where no call was made for it.
    pub fn without_charge(self, work: Work) -> EchoAccount {
        match work {
            Work::Derive => EchoAccount {
                judged: self.judged.without_last(),
                ..self
            },
            Work::CutAlone => EchoAccount {
                cuts: self.cuts.without_last(),
                ..self
            },
            Work::PlaceAlone => self,
        }
    }

    // The account after a refusal: held back by its own limit, never for less than it was already, or off, or as it was.
    pub fn refuse(
        self,
        refusal: Refusal,
        asked_under: Option<EchoesAnswer>,
        now: EpochMillis,
    ) -> EchoAccount {
        match refusal {
            Refusal::SubjectExhausted | Refusal::AccountGone => {
                let exhausted_until = now.plus_millis(EchoAccount::EXHAUSTED_MILLIS);
                EchoAccount {
                    held_until: self.held_until.max(exhausted_until),
                    ..self
                }
            }
            Refusal::AccountBusy => {
                let busy_until = now.plus_millis(EchoAccount::BUSY_MILLIS);
                EchoAccount {
                    held_until: self.held_until.max(busy_until),
                    ..self
                }
            }
            // An answer given since the claim is the person's later word, and stands.
            Refusal::EchoesOff if self.answer == asked_under => EchoAccount {
                answer: asked_under.map(|answer| EchoesAnswer::new(false, answer.answered_at)),
                ..self
            },
            Refusal::Declined | Refusal::Unusable => self.with_paid_answer(now),
            Refusal::ProviderFailed
            | Refusal::EmbedderFailed
            | Refusal::ResultGone
            | Refusal::ServiceUnavailable
            | Refusal::NoAnswer
            | Refusal::PassExpired
            | Refusal::PassRefused
            | Refusal::Unexpected
            | Refusal::EchoesOff
            | Refusal::Stopping => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hour(number: u64) -> EpochMillis {
        EpochMillis::new(number * 60 * 60 * 1_000)
    }

    fn turned_on() -> EchoAccount {
        let account = EchoAccount::first(AccountId::new("John Doe"));
        account.hear(EchoesAnswer::new(true, hour(1))).unwrap()
    }

    #[test]
    fn only_an_account_that_said_yes_is_served() {
        let unasked = EchoAccount::first(AccountId::new("John Doe"));
        let turned_off = turned_on().hear(EchoesAnswer::new(false, hour(2))).unwrap();

        assert!(!unasked.may_be_served(hour(3)));
        assert!(turned_on().may_be_served(hour(3)));
        assert!(!turned_off.may_be_served(hour(3)));
    }

    #[test]
    fn only_a_later_answer_changes_the_one_held() {
        let account = turned_on();

        for hour in [hour(0), hour(1)] {
            assert_eq!(account.clone().hear(EchoesAnswer::new(false, hour)), None);
        }

        let later = EchoesAnswer::new(false, hour(1).plus_millis(1));
        assert_eq!(account.hear(later).unwrap().answer(), Some(later));
    }

    #[test]
    fn an_account_is_judged_for_160_times_a_day() {
        let mut account = turned_on();
        for minute in 0..160 {
            let now = hour(5).plus_millis(minute * 60_000);
            assert!(account.may_be_served(now));
            account = account.serve(Work::Derive, now);
        }

        let day_later = hour(5 + 24);
        assert!(!account.may_be_served(EpochMillis::new(day_later.millis() - 1)));
        assert!(account.may_be_served(day_later));
        assert!(!account.serve(Work::Derive, day_later).may_be_served(day_later));
    }

    #[test]
    fn the_last_40_judgements_of_a_day_are_for_pages_saved_in_it() {
        let mut account = turned_on();
        for minute in 0..120 {
            let now = hour(5).plus_millis(minute * 60_000);
            assert!(account.may_look_back(now));
            account = account.serve(Work::Derive, now);
        }

        assert!(!account.may_look_back(hour(8)));
        assert!(account.may_be_served(hour(8)));

        let day_later = hour(5 + 24);
        assert!(!account.may_look_back(EpochMillis::new(day_later.millis() - 1)));
        assert!(account.may_look_back(day_later));
    }

    #[test]
    fn a_backlog_is_cut_100_times_a_month() {
        let last_of_january = hour(31 * 24 - 1);
        let mut account = turned_on();
        for _ in 0..100 {
            assert!(account.may_cut_backlog(last_of_january));
            account = account.serve(Work::CutAlone, last_of_january);
        }

        assert!(!account.may_cut_backlog(last_of_january));
        assert!(account.may_be_served(last_of_january));

        let february = hour(31 * 24);
        assert!(account.may_cut_backlog(february));
        let served = account.serve(Work::CutAlone, february);
        assert_eq!(served.cuts(), BacklogCuts::new(february.month(), 1));
    }

    #[test]
    fn a_claim_counts_what_it_may_pay_for() {
        let spent = |work: Work| {
            let account = turned_on().serve(work, hour(5));
            (
                account.served_at(),
                account.judged().times().len(),
                account.cuts().count(),
            )
        };

        assert_eq!(spent(Work::Derive), (hour(5), 1, 0));
        assert_eq!(spent(Work::CutAlone), (hour(5), 0, 1));
        assert_eq!(spent(Work::PlaceAlone), (hour(5), 0, 0));
    }

    #[test]
    fn a_claim_that_asked_nothing_gives_back_what_it_counted() {
        let spent = |work: Work| {
            let served = turned_on().serve(Work::Derive, hour(4)).serve(Work::CutAlone, hour(4));
            let account = served.serve(work, hour(5)).without_charge(work);
            (account.judged().times().to_vec(), account.cuts().count())
        };

        assert_eq!(spent(Work::Derive), (vec![hour(4)], 1));
        assert_eq!(spent(Work::CutAlone), (vec![hour(4)], 1));
        assert_eq!(spent(Work::PlaceAlone), (vec![hour(4)], 1));
    }

    #[test]
    fn an_account_at_its_own_limit_is_held_back() {
        let answer = turned_on().answer();
        let held_until =
            |refusal: Refusal| turned_on().refuse(refusal, answer, hour(5)).held_until();

        assert_eq!(held_until(Refusal::SubjectExhausted), hour(11));
        assert_eq!(
            held_until(Refusal::AccountBusy),
            hour(5).plus_millis(60_000)
        );
        assert_eq!(held_until(Refusal::AccountGone), hour(11));
        assert_eq!(held_until(Refusal::NoAnswer), EpochMillis::new(0));

        let held = turned_on().refuse(Refusal::SubjectExhausted, answer, hour(5));
        let busy_too = held.clone().refuse(Refusal::AccountBusy, answer, hour(6));
        assert_eq!(busy_too.held_until(), hour(11));
        let exhausted_again = held.clone().refuse(Refusal::SubjectExhausted, answer, hour(4));
        assert_eq!(exhausted_again.held_until(), hour(11));
        assert!(!held.may_be_served(EpochMillis::new(hour(11).millis() - 1)));
        assert!(held.may_be_served(hour(11)));
    }

    // It may be revived, and nobody asks the person again.
    #[test]
    fn a_gone_account_keeps_the_answer_the_person_gave() {
        let asked_under = turned_on().answer();
        let gone = turned_on().refuse(Refusal::AccountGone, asked_under, hour(5));

        assert_eq!(gone.answer(), Some(EchoesAnswer::new(true, hour(1))));
        assert!(gone.may_be_served(hour(11)));
    }

    #[test]
    fn an_account_the_platform_signs_for_no_more_is_off_until_it_is_told_otherwise() {
        let asked_under = turned_on().answer();
        let off = turned_on().refuse(Refusal::EchoesOff, asked_under, hour(5));
        assert_eq!(off.answer(), Some(EchoesAnswer::new(false, hour(1))));

        // The same yes, told once more, is none given since.
        assert_eq!(off.clone().hear(EchoesAnswer::new(true, hour(1))), None);

        let on_again = EchoesAnswer::new(true, hour(6));
        assert!(off.hear(on_again).unwrap().may_be_served(hour(6)));

        // The refusal of a pass asked for before the person's last word says nothing about it.
        let heard = turned_on().hear(on_again).unwrap();
        let refused = heard.refuse(Refusal::EchoesOff, asked_under, hour(7));
        assert_eq!(refused.answer(), Some(on_again));
    }
}
