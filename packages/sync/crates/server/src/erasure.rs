use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId, ScopeKey};

use crate::errors::{FaultCause, StoreFault};
use crate::ports::publisher::Frame;
use crate::ports::store::{Batch, RequestKey, ScopeHead, ScopeState};

// sync-server.md §9.4: what an erasure ends of one account, decided over what each act's locks hold. The
// account is closed first, then each tree it owns dies, then each scope it owns goes with its head. Each act
// takes only what the account still owns under its lock, so a second erasure, or one that failed halfway,
// goes on over what is left.
pub struct Erasure<'a> {
    account: &'a AccountId,
}

impl<'a> Erasure<'a> {
    pub fn new(account: &'a AccountId) -> Self {
        Self { account }
    }

    // Act 1: the account's row gone and its mark kept, with every replica and request of it its locks found,
    // and the account closed, which act 3 purges by.
    pub fn close(&self, replicas: &[ReplicaId], requests: &[RequestKey]) -> (Batch, ClosedAccount) {
        let mut batch = Batch::new();
        batch.erase_account(self.account.clone());

        for replica in replicas {
            batch.drop_replica(*replica);
        }
        for request in requests {
            batch.drop_request(request.clone());
        }

        let closed = ClosedAccount {
            account: self.account.clone(),
        };
        (batch, closed)
    }

    // Act 2: a tree of the account's, alive as its lock found it, dead at `at` with every overlay of it,
    // whoever's. Nothing of a tree that is dead, gone, or another's by now.
    pub fn kill(&self, tree: &ScopeKey, held: &[ScopeHead], at: EpochMs) -> Vec<ScopeHead> {
        let Some(head) = held.iter().find(|head| head.key() == tree) else {
            return Vec::new();
        };
        if head.owner() != self.account || !head.is_alive() {
            return Vec::new();
        }

        let alive = held.iter().filter(|head| head.is_alive());
        alive.map(|head| head.clone().killed(at)).collect()
    }

    // The deaths to publish of these heads, each dead one's, an overlay's before its tree's: a reader that
    // hears a death twice, as after a COMMIT whose answer was lost, changes nothing.
    pub fn deaths(heads: &[ScopeHead]) -> Vec<Frame> {
        let mut dead: Vec<&ScopeHead> = heads
            .iter()
            .filter(|head| match head.state() {
                ScopeState::Dead { .. } => true,
                ScopeState::Alive | ScopeState::Purged { .. } => false,
            })
            .collect();
        dead.sort_by_key(|head| head.key());

        dead.into_iter().map(|head| Frame::Death { head: head.clone() }).collect()
    }
}

// An account act 1 closed. Only `Erasure::close` makes one, and a scope's head goes with its rows only by one,
// so no sweep purges a scope whose head goes.
pub struct ClosedAccount {
    account: AccountId,
}

impl ClosedAccount {
    pub fn account(&self) -> &AccountId {
        &self.account
    }

    // Act 3: a scope of the account's and, when it is a tree, every overlay of it, whoever's, purged with
    // their heads. Nothing of a scope gone or another's by now; a tree still alive is a fault.
    pub fn purge(&self, scope: &ScopeKey, held: Vec<ScopeHead>) -> Result<Batch, StoreFault> {
        let mut batch = Batch::new();
        let Some(head) = held.iter().find(|head| head.key() == scope) else {
            return Ok(batch);
        };
        if head.owner() != &self.account {
            return Ok(batch);
        }

        for head in held {
            let key = head.key().clone();
            let Some(purged) = head.erased(self) else {
                return Err(StoreFault::Fault(FaultCause::ErasedAlive {
                    scope: Box::new(key),
                }));
            };
            batch.purge(purged);
        }
        Ok(batch)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{ProductName, TreeId};
    use sync_core::json::Json;

    use super::*;
    use crate::ports::store::PurgeEnd;

    #[test]
    fn a_tree_of_the_account_dies_with_every_overlay_of_it_and_one_dead_or_anothers_stays_as_it_is()
    {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let governor = registry.governor().unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let at = EpochMs::new(5_000).unwrap();

        let product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let tree_id = TreeId::new("b_00000001").unwrap();
        let tree = ScopeHead::tree(
            tree_id.clone(),
            john.clone(),
            product.key().clone(),
            governor,
        )
        .unwrap();
        let janes_overlay = ScopeHead::overlay(jane.clone(), tree_id.clone());
        let johns_overlay = ScopeHead::overlay(john.clone(), tree_id);
        let held = [tree.clone(), janes_overlay, johns_overlay];

        let erasure = Erasure::new(&john);
        let killed = erasure.kill(tree.key(), &held, at);
        let deaths: Vec<String> = Erasure::deaths(&killed)
            .iter()
            .map(|frame| match frame {
                Frame::Death { head } => format!("{} {}", head.key(), head.state().name()),
                Frame::Birth { .. } | Frame::Change { .. } | Frame::Erased { .. } => {
                    unreachable!("a kill publishes deaths alone")
                }
            })
            .collect();
        assert_eq!(
            deaths,
            [
                "acct:Jane Doe/overlay/b_00000001 dead",
                "acct:John Doe/overlay/b_00000001 dead",
                "tree:b_00000001 dead",
            ]
        );

        let dead = [tree.clone().killed(at)];
        let janes = [tree.clone()];
        let untouched = [
            erasure.kill(tree.key(), &dead, at),
            Erasure::new(&jane).kill(tree.key(), &janes, at),
            erasure.kill(tree.key(), &[], at),
        ];
        assert_eq!(untouched.map(|killed| killed.is_empty()), [true; 3]);
    }

    #[test]
    fn a_scope_of_the_account_goes_with_its_head_and_its_trees_overlays_and_an_alive_tree_faults() {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let governor = registry.governor().unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let at = EpochMs::new(5_000).unwrap();

        let product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let tree_id = TreeId::new("b_00000001").unwrap();
        let tree = ScopeHead::tree(
            tree_id.clone(),
            john.clone(),
            product.key().clone(),
            governor,
        )
        .unwrap();
        let janes_overlay = ScopeHead::overlay(jane.clone(), tree_id.clone()).killed(at);
        let johns_overlay_elsewhere =
            ScopeHead::overlay(john.clone(), TreeId::new("b_00000002").unwrap());

        let (_, closed) = Erasure::new(&john).close(&[], &[]);
        let dead_tree = vec![tree.clone().killed(at), janes_overlay];
        let purges = [
            closed.purge(tree.key(), dead_tree).unwrap(),
            closed.purge(product.key(), vec![product.clone()]).unwrap(),
            closed
                .purge(
                    johns_overlay_elsewhere.key(),
                    vec![johns_overlay_elsewhere.clone()],
                )
                .unwrap(),
        ];
        let purged: Vec<String> = purges
            .iter()
            .flat_map(|batch| batch.purges().iter())
            .map(|(scope, end)| format!("{scope} {}", end == &PurgeEnd::Goes))
            .collect();
        assert_eq!(
            purged,
            [
                "acct:Jane Doe/overlay/b_00000001 true",
                "tree:b_00000001 true",
                "acct:John Doe/probe true",
                "acct:John Doe/overlay/b_00000002 true",
            ]
        );
        assert_eq!(purges.map(|batch| batch.scopes().len()), [0; 3]);

        let (_, janes_closed) = Erasure::new(&jane).close(&[], &[]);
        let alive = closed.purge(tree.key(), vec![tree.clone()]);
        let janes = janes_closed.purge(tree.key(), vec![tree.clone().killed(at)]);
        assert_eq!(
            alive.map_err(|fault| fault.to_string()),
            Err("fault: tree:b_00000001 is alive as its owner's erasure purges it, and its readers have not heard it die".into())
        );
        assert_eq!(janes.map(|batch| batch.is_empty()), Ok(true));
    }
}
