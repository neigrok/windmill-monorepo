use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use domain::account::AccountId;
use tokio::sync::{Mutex as Line, OwnedMutexGuard};
use tokio::time::timeout;

// An account's claims go to the ledger one at a time, so that two of one purchase are never judged at once.
#[derive(Default)]
pub struct ClaimLines {
    lines: Mutex<HashMap<AccountId, Arc<Line<()>>>>,
}

impl ClaimLines {
    // One with the ledger, the rest behind it.
    const MOST_PER_ACCOUNT: usize = 4;
    const LONGEST_WAIT: Duration = Duration::from_secs(25);

    pub fn new() -> Self {
        Self::default()
    }

    // The account's turn, until it is dropped. None where its line is full, or its turn did not come in time.
    pub async fn wait_for_turn(&self, account: AccountId) -> Option<OwnedMutexGuard<()>> {
        let line = {
            let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
            // The map holds each line once, and each claim in it once more.
            lines.retain(|_, line| Arc::strong_count(line) > 1);
            let line = lines.entry(account).or_default();
            if Arc::strong_count(line) > Self::MOST_PER_ACCOUNT {
                return None;
            }
            Arc::clone(line)
        };

        timeout(Self::LONGEST_WAIT, line.lock_owned()).await.ok()
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[tokio::test]
    async fn an_accounts_claims_wait_their_turn_and_a_fifth_is_turned_away() {
        let lines = Arc::new(ClaimLines::new());
        let john = AccountId::new(Uuid::from_u128(1));
        let jane = AccountId::new(Uuid::from_u128(2));

        let first = lines.wait_for_turn(john).await;
        let waiting: Vec<_> = (0..3)
            .map(|_| {
                let lines = Arc::clone(&lines);
                tokio::spawn(async move { lines.wait_for_turn(john).await.is_some() })
            })
            .collect();
        tokio::task::yield_now().await;

        assert!(first.is_some());
        assert!(lines.wait_for_turn(john).await.is_none());
        assert!(lines.wait_for_turn(jane).await.is_some());
        assert!(waiting.iter().all(|waits| !waits.is_finished()));

        drop(first);
        for turn in waiting {
            assert!(turn.await.unwrap());
        }
        assert!(lines.wait_for_turn(john).await.is_some());
    }
}
