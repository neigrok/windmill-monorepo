use std::collections::HashMap;

use pages::clock::EpochMillis;

use crate::echo_account::EchoAccount;
use crate::ids::AccountId;

// An account's pages that are ready for a worker: how many, and since when the one that waits longest is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backlog {
    account: AccountId,
    ready_count: usize,
    oldest_ready_at: EpochMillis,
}

impl Backlog {
    pub fn new(account: AccountId, ready_count: usize, oldest_ready_at: EpochMillis) -> Backlog {
        Backlog {
            account,
            ready_count,
            oldest_ready_at,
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
    neglected_count: usize,
}

impl OwedWork {
    // A page of an account that is off waits for its person and is owed by nobody.
    pub fn new(
        backlogs: &[Backlog],
        accounts: &HashMap<AccountId, EchoAccount>,
        now: EpochMillis,
    ) -> OwedWork {
        let mut owed = OwedWork::default();

        for backlog in backlogs {
            let Some(account) = accounts.get(&backlog.account).filter(|account| account.is_on())
            else {
                continue;
            };

            let wait_millis = now.millis().saturating_sub(backlog.oldest_ready_at.millis());
            owed.ready_count += backlog.ready_count;
            owed.oldest_wait_millis = owed.oldest_wait_millis.max(wait_millis);
            owed.neglected_count += usize::from(account.is_neglected(backlog.oldest_ready_at, now));
        }

        owed
    }

    pub fn ready_count(&self) -> usize {
        self.ready_count
    }

    pub fn oldest_wait_millis(&self) -> u64 {
        self.oldest_wait_millis
    }

    // Accounts that nothing keeps from being served, and that were not for a day.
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
        };
        let accounts = [
            held("neglected", true, 0, 0, 0, 0),
            held("off", false, 0, 0, 0, 0),
            held("held back", true, 101 * day, 0, 0, 0),
            held("served today", true, 0, 100 * day, 0, 0),
            held("at the day's limit", true, 0, 0, 120, 0),
            held("at the month's limit", true, 0, 0, 0, 100),
            held("ready today", true, 0, 0, 0, 0),
        ];
        let backlog = |name: &str, ready_count, ready_day| {
            Backlog::new(
                AccountId::new(name),
                ready_count,
                EpochMillis::new(ready_day * day),
            )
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
        ];
        let accounts = accounts.map(|account| (account.account().clone(), account));

        let owed = OwedWork::new(&backlogs, &HashMap::from(accounts), now);

        assert_eq!(
            owed,
            OwedWork {
                ready_count: 55,
                oldest_wait_millis: 3 * day,
                neglected_count: 1,
            }
        );
    }
}
