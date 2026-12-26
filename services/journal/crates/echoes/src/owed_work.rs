use std::collections::HashMap;

use product_journal::clock::EpochMillis;

use crate::echo_account::EchoAccount;
use crate::ids::AccountId;

// What waits in an account: how many pages a worker may take and since when, and since when a page waits for its call's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backlog {
    account: AccountId,
    ready_count: usize,
    ready_since: Option<EpochMillis>,
    unanswered_since: Option<EpochMillis>,
}

impl Backlog {
    pub fn new(
        account: AccountId,
        ready_count: usize,
        ready_since: Option<EpochMillis>,
        unanswered_since: Option<EpochMillis>,
    ) -> Backlog {
        Backlog {
            account,
            ready_count,
            ready_since,
            unanswered_since,
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }
}

// What is owed to all who said yes to Echoes. It names nobody.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwedWork {
    ready_count: usize,
    oldest_wait_millis: u64,
    unanswered_millis: u64,
    neglected_count: usize,
}

impl OwedWork {
    // `paid_at` is when a paid call was last answered, whoever's. A page of an account that is off is owed by nobody.
    pub fn new(
        backlogs: &[Backlog],
        accounts: &HashMap<AccountId, EchoAccount>,
        paid_at: EpochMillis,
        now: EpochMillis,
    ) -> OwedWork {
        let waited = |since: EpochMillis| now.millis().saturating_sub(since.millis());
        let is_day_old = |since: EpochMillis| waited(since) >= EpochMillis::DAY_MILLIS;
        let mut owed = OwedWork::default();

        for backlog in backlogs {
            let Some(account) = accounts.get(&backlog.account).filter(|account| account.is_on())
            else {
                continue;
            };

            // A page whose call got no answer was taken up all the same, so each of the two waits is judged by itself.
            let is_unhindered = account.is_unhindered(now);
            let is_untaken = backlog
                .ready_since
                .is_some_and(|since| is_day_old(since.max(account.served_at())) && is_unhindered);
            let is_unanswered = backlog.unanswered_since.is_some_and(|since| {
                let is_excused = !is_unhindered && !account.is_unanswered_since(since, now);
                is_day_old(since.max(paid_at)) && !is_excused
            });
            let ready_millis = backlog.ready_since.map_or(0, waited);
            let unanswered_millis =
                backlog.unanswered_since.map_or(0, |since| waited(since.max(paid_at)));

            owed.ready_count += backlog.ready_count;
            owed.oldest_wait_millis = owed.oldest_wait_millis.max(ready_millis);
            owed.unanswered_millis = owed.unanswered_millis.max(unanswered_millis);
            owed.neglected_count += usize::from(is_untaken || is_unanswered);
        }

        owed
    }

    pub fn ready_count(&self) -> usize {
        self.ready_count
    }

    pub fn oldest_wait_millis(&self) -> u64 {
        self.oldest_wait_millis
    }

    // For how long paid calls have had no answer, where a page still waits for one.
    pub fn unanswered_millis(&self) -> u64 {
        self.unanswered_millis
    }

    // Accounts that nothing of their own keeps waiting, and for which nothing was derived in a day.
    pub fn neglected_count(&self) -> usize {
        self.neglected_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::echo_account::{BacklogCuts, EchoesAnswer};
    use crate::ids::Version;
    use crate::work::RecentJudgements;

    #[test]
    fn work_is_owed_to_those_who_said_yes_and_neglected_where_nothing_keeps_it_waiting_for_a_day() {
        let day = EpochMillis::DAY_MILLIS;
        let now = EpochMillis::new(100 * day);
        let paid_at = EpochMillis::new(97 * day);
        let held = |name: &str, is_on, held_until, served_at, judged: usize, cuts| {
            EchoAccount::held(
                AccountId::new(name),
                Some(EchoesAnswer::new(is_on, EpochMillis::new(0))),
                EpochMillis::new(held_until),
                EpochMillis::new(served_at),
                RecentJudgements::new(vec![now; judged]),
                BacklogCuts::new(now.month(), cuts),
                Version::new(1),
            )
            .with_paid_answer(paid_at)
        };
        let accounts = [
            held("neglected", true, 0, 0, 0, 0),
            held("off", false, 0, 0, 0, 0),
            held("held back", true, 101 * day, 0, 0, 0),
            held("served today", true, 0, 100 * day, 0, 0),
            held("at the day's limit", true, 0, 0, 120, 0),
            held("at the month's limit", true, 0, 0, 0, 100),
            held("ready today", true, 0, 0, 0, 0),
            held("without an answer", true, 0, 100 * day, 0, 0),
            held("without an answer today", true, 0, 100 * day, 0, 0),
            held("held back without an answer", true, 101 * day, 0, 0, 0),
            held("at the month's limit in vain", true, 0, 100 * day, 0, 100),
            held(
                "at the month's limit by answers",
                true,
                0,
                100 * day,
                0,
                100,
            ),
        ];
        let time = |number: u64| EpochMillis::new(number * day);
        let backlog = |name: &str, ready_count, ready_day| {
            Backlog::new(
                AccountId::new(name),
                ready_count,
                Some(time(ready_day)),
                None,
            )
        };
        let unanswered = |name: &str, since_day| {
            Backlog::new(AccountId::new(name), 0, None, Some(time(since_day)))
        };
        let backlogs = [
            backlog("neglected", 5, 98),
            backlog("off", 1_000, 1),
            backlog("held back", 10, 97),
            backlog("served today", 10, 98),
            backlog("at the day's limit", 10, 98),
            backlog("at the month's limit", 10, 98),
            backlog("ready today", 10, 100),
            backlog("never asked", 1_000, 1),
            unanswered("without an answer", 96),
            unanswered("without an answer today", 100),
            unanswered("held back without an answer", 96),
            unanswered("at the month's limit in vain", 98),
            unanswered("at the month's limit by answers", 96),
            unanswered("off", 1),
        ];
        let accounts = accounts.map(|account| (account.account().clone(), account));

        let owed = OwedWork::new(&backlogs, &HashMap::from(accounts), paid_at, now);

        assert_eq!(
            owed,
            OwedWork {
                ready_count: 55,
                oldest_wait_millis: 3 * day,
                unanswered_millis: 3 * day,
                neglected_count: 3,
            }
        );
    }
}
