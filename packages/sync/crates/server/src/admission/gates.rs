use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;

use sync_core::id::AccountId;
use sync_core::limits::{ADMISSION_ATTEMPTS, LOCK_TIMEOUT};
use tokio::sync::{Mutex, MutexGuard};
use tokio::time;

use crate::errors::{AdapterReport, StoreFault, TransientCause};
use crate::ports::store::ScopeHead;

// What spreads owners over the stripes.
pub trait KeyHash: Send + Sync {
    fn hash(&self, owner: &AccountId) -> u64;
}

// A hash under this process's own random keys, so no chosen id lands on a victim's stripe.
#[derive(Default)]
pub struct RandomKeyHash {
    keys: RandomState,
}

impl RandomKeyHash {
    pub fn new() -> Self {
        Self::default()
    }
}

impl KeyHash for RandomKeyHash {
    fn hash(&self, owner: &AccountId) -> u64 {
        self.keys.hash_one(owner)
    }
}

// Step 3.1's owner gates, a fixed set of stripes keyed by a hash; no scope has a gate of its own.
pub struct Gates {
    owners: Box<[Mutex<()>]>,
    keys: Arc<dyn KeyHash>,
}

// What a write holds through commit and publication: its caller's gate and those of the owners it learned of.
pub struct Held<'g> {
    gates: &'g Gates,
    owners: BTreeMap<usize, MutexGuard<'g, ()>>,
}

// Step 15 found another owner's gate held: whose gate to wait out, and every owner learned.
#[derive(Debug, PartialEq)]
pub struct Contention {
    contended: AccountId,
    learned: BTreeSet<AccountId>,
}

// The attempts of a write that kills others' overlays: the owners the next one holds, and whom each one before met.
pub struct Attempts {
    owners: BTreeSet<AccountId>,
    contended: Vec<AccountId>,
}

impl Gates {
    pub const STRIPES: usize = 4_096;
    pub const ADAPTER: &str = "gates";

    pub fn new(keys: Arc<dyn KeyHash>) -> Self {
        Self {
            owners: (0..Self::STRIPES).map(|_| Mutex::new(())).collect(),
            keys,
        }
    }

    // The owners' gates in one ascending pass, each in `LOCK_TIMEOUT_MS`.
    pub async fn hold(&self, owners: &BTreeSet<AccountId>) -> Result<Held<'_>, StoreFault> {
        let stripes: BTreeMap<usize, &AccountId> =
            owners.iter().map(|owner| (self.stripe(owner), owner)).collect();
        let mut owners_held = BTreeMap::new();
        for (stripe, owner) in stripes {
            let held = Self::wait(&self.owners[stripe], owner).await?;
            owners_held.insert(stripe, held);
        }

        Ok(Held {
            gates: self,
            owners: owners_held,
        })
    }

    // A contended owner's gate waited for holding nothing, then let go, before the next attempt.
    pub async fn wait_out(&self, owner: &AccountId) -> Result<(), StoreFault> {
        let gate = &self.owners[self.stripe(owner)];
        let held = Self::wait(gate, owner).await?;
        drop(held);

        Ok(())
    }

    fn stripe(&self, owner: &AccountId) -> usize {
        let Ok(stripe) = usize::try_from(self.keys.hash(owner) % Self::STRIPES as u64) else {
            unreachable!("a remainder below STRIPES fits a usize");
        };
        stripe
    }

    // One owner's stripe, taken at once when free, else within `LOCK_TIMEOUT_MS`, else transient naming her.
    async fn wait<'m>(
        mutex: &'m Mutex<()>,
        owner: &AccountId,
    ) -> Result<MutexGuard<'m, ()>, StoreFault> {
        if let Ok(held) = mutex.try_lock() {
            return Ok(held);
        }

        time::timeout(LOCK_TIMEOUT, mutex.lock()).await.map_err(|_| {
            let owner = owner.as_str();
            let detail = format!("the owner gate of {owner} stayed held past {LOCK_TIMEOUT:?}");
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
            let stripe = gates.stripe(owner);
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

impl Attempts {
    pub fn new(caller: &AccountId) -> Self {
        Self {
            owners: BTreeSet::from([caller.clone()]),
            contended: Vec::new(),
        }
    }

    pub fn owners(&self) -> &BTreeSet<AccountId> {
        &self.owners
    }

    // The next attempt, also holding the owners the contention learned; past `ADMISSION_ATTEMPTS`, transient.
    pub fn rerun_after(self, contention: &Contention) -> Result<Self, StoreFault> {
        let mut contended = self.contended;
        contended.push(contention.contended().clone());
        if contended.len() == ADMISSION_ATTEMPTS {
            let cause = TransientCause::Contended { contended };
            return Err(StoreFault::Transient(cause));
        }

        let mut owners = self.owners;
        owners.extend(contention.learned().iter().cloned());
        Ok(Self { owners, contended })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sync_core::id::{ProductName, TreeId};
    use tokio::time::Instant;

    use super::*;

    // Each owner on a stripe of its own, in the order listed.
    struct ListedOwners(Vec<AccountId>);

    impl KeyHash for ListedOwners {
        fn hash(&self, owner: &AccountId) -> u64 {
            let listed = self.0.iter().position(|listed| listed == owner);
            listed.unwrap() as u64
        }
    }

    #[tokio::test(start_paused = true)]
    async fn step_fifteen_passes_its_own_gates_and_stops_at_once_at_another_admissions_learning_every_owner()
     {
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let gates = Gates::new(Arc::new(ListedOwners(vec![john.clone(), jane.clone()])));

        let johns_product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let janes_overlay = ScopeHead::overlay(jane.clone(), TreeId::new("b_00000001").unwrap());

        let janes_admission = gates.hold(&BTreeSet::from([jane.clone()])).await.unwrap();
        let mut johns_admission = gates.hold(&BTreeSet::from([john.clone()])).await.unwrap();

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
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let gates = Gates::new(Arc::new(ListedOwners(vec![john.clone(), jane.clone()])));

        let janes_held = gates.hold(&BTreeSet::from([jane.clone()])).await.unwrap();
        let both = BTreeSet::from([john.clone(), jane]);
        let mut johns = Box::pin(gates.hold(&both));

        let waiting = time::timeout(Duration::from_millis(100), &mut johns).await;
        let lower_taken = gates.owners[gates.stripe(&john)].try_lock().is_err();
        drop(janes_held);
        let johns = johns.await;

        assert!(waiting.is_err());
        assert!(lower_taken);
        assert!(johns.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_out_an_owner_waits_for_its_gate_and_then_lets_it_go() {
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let gates = Gates::new(Arc::new(ListedOwners(vec![john, jane.clone()])));

        let janes_held = gates.hold(&BTreeSet::from([jane.clone()])).await.unwrap();
        let mut waiting_out = Box::pin(gates.wait_out(&jane));
        let waiting = time::timeout(Duration::from_millis(100), &mut waiting_out).await;
        drop(janes_held);
        let waited = waiting_out.await;
        let let_go = gates.owners[gates.stripe(&jane)].try_lock().is_ok();

        assert!(waiting.is_err());
        assert_eq!(waited, Ok(()));
        assert!(let_go);
    }

    #[test]
    fn a_random_key_hash_keys_each_instance_of_its_own_so_no_chosen_id_lands_on_a_known_stripe() {
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let one = RandomKeyHash::new();
        let another = RandomKeyHash::new();

        let johns = one.hash(&john);
        let johns_again = one.hash(&john);
        let janes = one.hash(&jane);
        let johns_elsewhere = another.hash(&john);

        assert_eq!(johns_again, johns);
        assert_ne!(janes, johns);
        assert_ne!(johns_elsewhere, johns);
    }
}
