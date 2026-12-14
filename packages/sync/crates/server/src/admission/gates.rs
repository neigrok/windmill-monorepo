use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hash, RandomState};

use sync_core::id::{AccountId, ScopeKey};
use sync_core::limits::LOCK_TIMEOUT;
use tokio::sync::{Mutex, MutexGuard};
use tokio::time;

use crate::errors::{AdapterReport, StoreFault, TransientCause};
use crate::ports::store::ScopeHead;

// Step 3.1: the owner gates, then the scope mutex, each a fixed set of stripes keyed by a hash.
pub struct Gates {
    owners: Box<[Mutex<()>]>,
    scopes: Box<[Mutex<()>]>,
    keys: RandomState,
}

// The gates an admission holds through commit and publication: owner gates, then its scope's mutex.
pub struct Held<'g> {
    gates: &'g Gates,
    owners: BTreeMap<usize, MutexGuard<'g, ()>>,
    _scope: MutexGuard<'g, ()>,
}

// Step 15 found another owner's gate held: whose gate to wait out, and every owner learned.
#[derive(Debug, PartialEq)]
pub struct Contention {
    contended: AccountId,
    learned: BTreeSet<AccountId>,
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

    // The owners' gates in one ascending pass, then the scope's mutex, each in `LOCK_TIMEOUT_MS`.
    pub async fn hold(
        &self,
        owners: &BTreeSet<AccountId>,
        scope: &ScopeKey,
    ) -> Result<Held<'_>, StoreFault> {
        let stripes: BTreeMap<usize, &AccountId> =
            owners.iter().map(|owner| (self.stripe(owner), owner)).collect();
        let mut owners_held = BTreeMap::new();
        for (stripe, owner) in stripes {
            let held = Self::wait(&self.owners[stripe], "the owner gate", owner.as_str()).await?;
            owners_held.insert(stripe, held);
        }

        let scope_mutex = &self.scopes[self.stripe(scope)];
        let scope_held = Self::wait(scope_mutex, "the scope mutex", scope.as_str()).await?;

        Ok(Held {
            gates: self,
            owners: owners_held,
            _scope: scope_held,
        })
    }

    // A contended owner's gate waited for holding nothing, then let go, before the next attempt.
    pub async fn wait_out(&self, owner: &AccountId) -> Result<(), StoreFault> {
        let gate = &self.owners[self.stripe(owner)];
        let held = Self::wait(gate, "the owner gate", owner.as_str()).await?;
        drop(held);

        Ok(())
    }

    // A key's stripe under this process's random hash keys, so no chosen id lands on a victim's.
    pub fn stripe<K: Hash + ?Sized>(&self, key: &K) -> usize {
        let hash = self.keys.hash_one(key);
        let Ok(stripe) = usize::try_from(hash % Self::STRIPES as u64) else {
            unreachable!("a remainder below STRIPES fits a usize");
        };
        stripe
    }

    // One stripe, taken at once when free, else within `LOCK_TIMEOUT_MS`, else transient naming it.
    async fn wait<'m>(
        mutex: &'m Mutex<()>,
        gate: &'static str,
        key: &str,
    ) -> Result<MutexGuard<'m, ()>, StoreFault> {
        if let Ok(held) = mutex.try_lock() {
            return Ok(held);
        }

        time::timeout(LOCK_TIMEOUT, mutex.lock()).await.map_err(|_| {
            let detail = format!("{gate} of {key} stayed held past {LOCK_TIMEOUT:?}");
            StoreFault::Transient(TransientCause::LockTimeout(AdapterReport::new(
                Self::ADAPTER,
                &detail,
            )))
        })
    }
}

impl<'g> Held<'g> {
    // Step 15: the gate of each owner of these scopes not held yet, tried without waiting.
    pub fn try_owners(&mut self, heads: &[ScopeHead]) -> Result<(), Contention> {
        let owners: BTreeSet<&AccountId> = heads.iter().map(ScopeHead::owner).collect();

        let gates: &'g Gates = self.gates;
        for owner in &owners {
            let stripe = gates.stripe(*owner);
            if self.owners.contains_key(&stripe) {
                continue;
            }
            let Ok(held) = gates.owners[stripe].try_lock() else {
                return Err(Contention {
                    contended: (*owner).clone(),
                    learned: owners.iter().map(|owner| (*owner).clone()).collect(),
                });
            };
            self.owners.insert(stripe, held);
        }

        Ok(())
    }
}

impl Contention {
    pub fn contended(&self) -> &AccountId {
        &self.contended
    }

    pub fn learned(&self) -> &BTreeSet<AccountId> {
        &self.learned
    }
}

impl Default for Gates {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sync_core::id::{ProductName, ScopeRef, TreeId};
    use tokio::time::Instant;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn step_fifteen_passes_its_own_gates_and_stops_at_once_at_another_admissions_learning_every_owner()
     {
        let gates = Gates::new();
        let product = ScopeRef::new("self/probe").unwrap();
        let product_of = |account: &AccountId| ScopeKey::new(&product, Some(account)).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let others: Vec<AccountId> = ["Jane Doe", "Kate Roe", "Mary Major", "Richard Roe"]
            .map(|name| AccountId::new(name).unwrap())
            .into_iter()
            .filter(|other| {
                gates.stripe(other) != gates.stripe(&john)
                    && gates.stripe(&product_of(other)) != gates.stripe(&product_of(&john))
            })
            .collect();
        let jane = others.first().unwrap();
        let johns_product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let janes_overlay = ScopeHead::overlay(jane.clone(), TreeId::new("b_00000001").unwrap());

        let janes_admission = gates.hold(&BTreeSet::from([jane.clone()]), &product_of(jane)).await;
        let janes_admission = janes_admission.unwrap();
        let johns_admission = gates.hold(&BTreeSet::from([john.clone()]), &product_of(&john)).await;
        let mut johns_admission = johns_admission.unwrap();

        let started = Instant::now();
        let own = johns_admission.try_owners(std::slice::from_ref(&johns_product));
        let contended = johns_admission.try_owners(&[johns_product.clone(), janes_overlay.clone()]);
        let stopped = started.elapsed();
        drop(janes_admission);
        let released = johns_admission.try_owners(&[johns_product, janes_overlay]);

        assert_eq!(own, Ok(()));
        assert_eq!(
            contended,
            Err(Contention {
                contended: jane.clone(),
                learned: BTreeSet::from([john, jane.clone()]),
            })
        );
        assert_eq!(stopped, Duration::ZERO);
        assert_eq!(released, Ok(()));
    }

    #[tokio::test(start_paused = true)]
    async fn the_owner_gates_are_taken_in_one_ascending_pass_so_a_wait_on_a_higher_stripe_holds_the_lower()
     {
        let gates = Gates::new();
        let product = ScopeRef::new("self/probe").unwrap();
        let product_of = |account: &AccountId| ScopeKey::new(&product, Some(account)).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let other = ["Jane Doe", "Kate Roe", "Mary Major", "Richard Roe"]
            .map(|name| AccountId::new(name).unwrap())
            .into_iter()
            .find(|other| gates.stripe(other) != gates.stripe(&john))
            .unwrap();
        let mut by_stripe = [john.clone(), other.clone()];
        by_stripe.sort_by_key(|owner| gates.stripe(owner));
        let [lower, higher] = by_stripe;

        let higher_held = gates.hold(&BTreeSet::from([higher.clone()]), &product_of(&higher)).await;
        let higher_held = higher_held.unwrap();
        let both = BTreeSet::from([john.clone(), other]);
        let johns_product = product_of(&john);
        let mut johns = Box::pin(gates.hold(&both, &johns_product));

        let waiting = time::timeout(Duration::from_millis(100), &mut johns).await;
        let lower_taken = gates.owners[gates.stripe(&lower)].try_lock().is_err();
        drop(higher_held);
        let johns = johns.await;

        assert!(waiting.is_err());
        assert!(lower_taken);
        assert!(johns.is_ok());
    }
}
