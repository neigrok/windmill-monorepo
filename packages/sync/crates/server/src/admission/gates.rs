use std::hash::{BuildHasher, Hash, RandomState};

use sync_core::id::{AccountId, ScopeKey};
use sync_core::limits::LOCK_TIMEOUT;
use tokio::sync::{Mutex, MutexGuard};
use tokio::time;

use crate::errors::{AdapterReport, StoreFault, TransientCause};

// Step 3.1: the owner gate, then the scope mutex, each a fixed set of stripes keyed by a hash.
pub struct Gates {
    owners: Box<[Mutex<()>]>,
    scopes: Box<[Mutex<()>]>,
    keys: RandomState,
}

// Both gates of one admission, held through its commit and its publication.
pub struct Held<'g> {
    _owner: MutexGuard<'g, ()>,
    _scope: MutexGuard<'g, ()>,
}

impl Gates {
    pub const STRIPES: usize = 4_096;
    pub const ADAPTER: &str = "gates";

    pub fn new() -> Self {
        Self {
            owners: (0..Self::STRIPES).map(|_| Mutex::new(())).collect(),
            scopes: (0..Self::STRIPES).map(|_| Mutex::new(())).collect(),
            keys: RandomState::new(),
        }
    }

    // The owner's gate, then the scope's mutex, each within `LOCK_TIMEOUT_MS`, else transient.
    pub async fn hold(&self, owner: &AccountId, scope: &ScopeKey) -> Result<Held<'_>, StoreFault> {
        let owner_gate = &self.owners[self.stripe(owner)];
        let owner_held = match owner_gate.try_lock() {
            Ok(held) => held,
            Err(_) => time::timeout(LOCK_TIMEOUT, owner_gate.lock()).await.map_err(|_| {
                let detail = format!(
                    "the owner gate of {} stayed held past {LOCK_TIMEOUT:?}",
                    owner.as_str()
                );
                StoreFault::Transient(TransientCause::LockTimeout(AdapterReport::new(
                    Self::ADAPTER,
                    &detail,
                )))
            })?,
        };

        let scope_mutex = &self.scopes[self.stripe(scope)];
        let scope_held = match scope_mutex.try_lock() {
            Ok(held) => held,
            Err(_) => time::timeout(LOCK_TIMEOUT, scope_mutex.lock()).await.map_err(|_| {
                let detail =
                    format!("the scope mutex of {scope} stayed held past {LOCK_TIMEOUT:?}");
                StoreFault::Transient(TransientCause::LockTimeout(AdapterReport::new(
                    Self::ADAPTER,
                    &detail,
                )))
            })?,
        };

        Ok(Held::new(owner_held, scope_held))
    }

    // A key's stripe under this process's random hash keys, so no chosen id lands on a victim's.
    pub fn stripe<K: Hash + ?Sized>(&self, key: &K) -> usize {
        let hash = self.keys.hash_one(key);
        usize::try_from(hash % Self::STRIPES as u64).unwrap_or(0)
    }
}

impl<'g> Held<'g> {
    pub fn new(owner: MutexGuard<'g, ()>, scope: MutexGuard<'g, ()>) -> Self {
        Self {
            _owner: owner,
            _scope: scope,
        }
    }
}

impl Default for Gates {
    fn default() -> Self {
        Self::new()
    }
}
