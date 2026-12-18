use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use sync_core::id::AccountId;
use tokio::sync::{Mutex, OwnedMutexGuard};

// One erasure in flight per account: another waits its turn outside the engine's threads, then finds nothing to erase.
pub struct ErasureTurns {
    stripes: Vec<Arc<Mutex<()>>>,
}

impl ErasureTurns {
    // Accounts share a stripe by their hash, so the turns hold the same memory whatever ids are asked; erasures are rare.
    pub const STRIPES: u64 = 64;

    pub fn new() -> Self {
        let stripes = (0..Self::STRIPES).map(|_| Arc::new(Mutex::new(()))).collect();

        Self { stripes }
    }

    // The account's turn, once every erasure of its stripe that took one before has let it go.
    pub async fn take(&self, account: &AccountId) -> OwnedMutexGuard<()> {
        let mut hasher = DefaultHasher::new();
        account.hash(&mut hasher);
        let index = usize::try_from(hasher.finish() % Self::STRIPES).unwrap_or_default();

        let Some(turn) = self.stripes.get(index) else {
            unreachable!("a stripe's index is below STRIPES");
        };
        Arc::clone(turn).lock_owned().await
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
        let johns_second = johns_second.now_or_never();

        assert!(second_waited);
        assert!(johns_second.is_some());
    }
}
