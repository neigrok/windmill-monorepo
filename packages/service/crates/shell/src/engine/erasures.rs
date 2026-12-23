use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;

use sync_core::id::AccountId;
use tokio::sync::{Mutex, OwnedMutexGuard};

// One erasure in flight per account: another waits its turn outside the engine's threads, then finds nothing to erase.
pub struct ErasureTurns {
    hasher: RandomState,
    stripes: Vec<Arc<Mutex<()>>>,
}

impl ErasureTurns {
    // Accounts share a stripe by their hash, so the turns hold one memory whatever ids are asked; erasures are rare.
    pub const STRIPES: usize = 64;

    pub fn new() -> Self {
        let stripes = (0..Self::STRIPES).map(|_| Arc::new(Mutex::new(()))).collect();

        Self {
            hasher: RandomState::new(),
            stripes,
        }
    }

    // The account's turn, once every erasure of its stripe that took one before has let it go.
    pub async fn take(&self, account: &AccountId) -> OwnedMutexGuard<()> {
        let stripe = self.hasher.hash_one(account) as usize % Self::STRIPES;

        Arc::clone(&self.stripes[stripe]).lock_owned().await
    }
}

impl Default for ErasureTurns {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    #[tokio::test]
    async fn a_second_erasure_of_an_account_waits_for_the_first_and_lets_go_when_it_ends() {
        let turns = ErasureTurns::new();
        let john = AccountId::new("u-john-doe").unwrap();

        let johns_first = turns.take(&john).await;
        let johns_second = turns.take(&john);
        tokio::pin!(johns_second);
        let second_waited = johns_second.as_mut().now_or_never().is_none();

        drop(johns_first);
        let second_went_on = johns_second.now_or_never().is_some();

        assert_eq!([second_waited, second_went_on], [true, true]);
    }
}
