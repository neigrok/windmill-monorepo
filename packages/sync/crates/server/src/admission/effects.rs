use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordId, RecordKey, ScopeKey, ScopePlace, TreeId};
use sync_core::json::Json;

use crate::access::Reader;
use crate::admission::working::Working;
use crate::ports::product::Declared;
use crate::ports::store::{LockMode, ScopeLocks};
use crate::refusal::{Refusal, RefusalCode};

// Step 8: the scopes beyond its own an intent's rules and command declare, its effects' only reach.
#[derive(Default)]
pub struct Targets {
    scopes: BTreeSet<ScopeKey>,
}

impl Targets {
    // The union of what the rules and the command declared, less the intent's own scope.
    pub fn new(origin: &ScopeKey, declared: &[Declared]) -> Self {
        let scopes = declared
            .iter()
            .flat_map(|declared| declared.scopes().iter())
            .filter(|scope| *scope != origin)
            .cloned()
            .collect();
        Self { scopes }
    }

    pub fn scopes(&self) -> &BTreeSet<ScopeKey> {
        &self.scopes
    }

    // Whether a target is the tree or an overlay of it, whose tree is held with it.
    pub fn names(&self, tree: &TreeId) -> bool {
        self.scopes.iter().any(|target| match target.place() {
            ScopePlace::Tree(named) | ScopePlace::Overlay { tree: named, .. } => named == *tree,
            ScopePlace::Product { .. } => false,
        })
    }

    // Each target tree's governing id, locked first so an absent tree races no owner's create.
    pub fn governing_ids(&self, registry: &Registry) -> Vec<RecordKey> {
        let Some(governor) = registry.governor() else {
            return Vec::new();
        };

        let governing: BTreeSet<RecordKey> = self
            .scopes
            .iter()
            .filter_map(|target| {
                let tree = match target.place() {
                    ScopePlace::Tree(tree) | ScopePlace::Overlay { tree, .. } => tree,
                    ScopePlace::Product { .. } => return None,
                };
                let id = RecordId::new(&Json::String(tree.as_str().into())).ok()?;
                Some(RecordKey::new(governor, id))
            })
            .collect();
        governing.into_iter().collect()
    }

    // Each overlay's tree, held in the one mode only a death conflicts with, ahead of its overlay.
    pub fn tree_locks(&self) -> ScopeLocks {
        let mut locks = ScopeLocks::new();
        for target in &self.scopes {
            match target.place() {
                ScopePlace::Overlay { tree, .. } => {
                    locks.lock(ScopeKey::tree(&tree), LockMode::KeyShare);
                }
                ScopePlace::Product { .. } | ScopePlace::Tree(_) => {}
            }
        }
        locks
    }

    // Every target in the mode a write takes, in one ascending pass after the trees.
    pub fn locks(&self) -> ScopeLocks {
        let mut locks = ScopeLocks::new();
        for target in &self.scopes {
            locks.lock(target.clone(), LockMode::NoKeyUpdate);
        }
        locks
    }

    // Each target answers as step 3.7 would, an overlay as its tree; an absent one waits for 14.
    pub fn refuse(&self, working: &Working, caller: &AccountId) -> Result<(), Refusal> {
        let reader = Reader::new(Some(caller));
        for target in &self.scopes {
            match target.place() {
                ScopePlace::Product { account, .. } => {
                    if account != *caller {
                        return Err(Refusal::new(RefusalCode::Forbidden));
                    }
                }
                ScopePlace::Tree(_) => {
                    let Some(head) = working.head(target) else {
                        continue;
                    };
                    reader.owned_tree(Some(head))?;
                }
                ScopePlace::Overlay { account, tree } => {
                    if account != *caller {
                        return Err(Refusal::new(RefusalCode::Forbidden));
                    }
                    reader.tree(working.head(&ScopeKey::tree(&tree))).admitted()?;
                }
            }
        }

        Ok(())
    }

    // After step 14: a target no scope holds and no governing create here made is `not-found`, but
    // for one a scoped command's admission wrote nothing into (§6.4).
    pub fn refuse_absent(&self, working: &Working) -> Result<(), Refusal> {
        let written: BTreeSet<&ScopeKey> =
            working.records().in_order().map(|record| record.address().scope()).collect();
        let mut absent = self.scopes.iter().filter(|target| working.head(target).is_none());
        let scoped = working.intent().scoped_effects();
        if absent.any(|target| !scoped || written.contains(target)) {
            return Err(Refusal::new(RefusalCode::NotFound));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::id::ProductName;

    use super::*;
    use crate::admission::shape;
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, ScopeHead};

    #[test]
    fn a_target_answers_as_an_intent_in_it_so_a_tree_the_caller_cannot_read_is_not_found_as_an_absent_one_is()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let board = registry.type_decl("board").unwrap().id();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let dead_at = EpochMs::new(5_000).unwrap();
        let johns_product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let janes_product = ScopeHead::product(jane.clone(), ProductName::new("probe").unwrap());
        let tree = |id: &str, owner: &AccountId, governing: &ScopeHead| {
            let id = TreeId::new(id).unwrap();
            ScopeHead::tree(id, owner.clone(), governing.key().clone(), board).unwrap()
        };
        let johns_tree = tree("b_00000001", &john, &johns_product);
        let johns_dead_tree = tree("b_00000002", &john, &johns_product).killed(dead_at);
        let janes_private_tree = tree("b_00000003", &jane, &janes_product);
        let janes_open_tree = tree("b_00000004", &jane, &janes_product).with_open(true);
        let janes_dead_tree = tree("b_00000005", &jane, &janes_product).with_open(true);
        let janes_dead_tree = janes_dead_tree.killed(dead_at);
        let absent_tree = tree("b_00000006", &john, &johns_product);
        let overlay_of_private =
            ScopeHead::overlay(john.clone(), TreeId::new("b_00000003").unwrap());
        let overlay_of_open = ScopeHead::overlay(john.clone(), TreeId::new("b_00000004").unwrap());
        let janes_overlay_of_open =
            ScopeHead::overlay(jane.clone(), TreeId::new("b_00000004").unwrap());

        let intent = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
                "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
        )
        .unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        let server = Origin::Server { request: None };
        let intent = shape::check(&registry, &john, &server, &intent, server_now).unwrap();
        let locked = [
            &johns_product,
            &janes_product,
            &johns_tree,
            &johns_dead_tree,
            &janes_private_tree,
            &janes_open_tree,
            &janes_dead_tree,
        ];
        let locked = locked.map(|head| HeldScope::new(head.clone(), false)).to_vec();
        let working = Working::new(intent, server_now).with_locked(locked);

        let targets = [
            johns_tree.key(),
            johns_dead_tree.key(),
            janes_private_tree.key(),
            janes_open_tree.key(),
            janes_dead_tree.key(),
            overlay_of_private.key(),
            overlay_of_open.key(),
            janes_overlay_of_open.key(),
            janes_product.key(),
            absent_tree.key(),
        ];
        let answers = targets.map(|target| {
            let declared = Declared::new(BTreeSet::from([target.clone()]));
            Targets::new(johns_product.key(), &[declared]).refuse(&working, &john)
        });
        let absent = Targets::new(
            johns_product.key(),
            &[Declared::new(BTreeSet::from([absent_tree.key().clone()]))],
        );
        let before_created = absent.refuse_absent(&working);
        let working = working.with_created_tree(absent_tree.clone());
        let after_created = absent.refuse_absent(&working);

        let captured = Json::parse(
            br#"{"scope": "self/probe", "cmd": {"name": "probe.capture", "args": {}}}"#,
        )
        .unwrap();
        let captured = shape::check(&registry, &john, &server, &captured, server_now).unwrap();
        let captured = absent.refuse_absent(&Working::new(captured, server_now));

        let not_found = Err(Refusal::new(RefusalCode::NotFound));
        let forbidden = Err(Refusal::new(RefusalCode::Forbidden));
        assert_eq!(
            answers,
            [
                Ok(()),
                Err(Refusal::new(RefusalCode::ScopeDead)),
                not_found.clone(),
                forbidden.clone(),
                not_found.clone(),
                not_found.clone(),
                Ok(()),
                forbidden.clone(),
                forbidden,
                Ok(()),
            ]
        );
        assert_eq!(
            [before_created, after_created, captured],
            [not_found, Ok(()), Ok(())]
        );
    }

    #[test]
    fn the_targets_lock_each_overlays_tree_shared_then_every_target_and_their_governing_ids_once() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let origin = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let tree = ScopeKey::named(&ScopePlace::Tree(TreeId::new("b_00000001").unwrap()));
        let overlay = ScopeHead::overlay(john, TreeId::new("b_00000001").unwrap());
        let declared = Declared::new(BTreeSet::from([
            origin.key().clone(),
            tree.clone(),
            overlay.key().clone(),
        ]));

        let targets = Targets::new(origin.key(), &[declared]);

        let modes = |locks: &ScopeLocks| -> Vec<String> {
            let locks = locks.locks().iter();
            locks.map(|(scope, lock)| format!("{scope} {:?}", lock.mode())).collect()
        };
        let governing = targets.governing_ids(&registry);
        let governing: Vec<String> =
            governing.iter().map(|key| key.id().canonical().as_str().to_string()).collect();
        assert_eq!(
            targets.scopes().iter().map(ScopeKey::as_str).collect::<Vec<_>>(),
            ["acct:John Doe/overlay/b_00000001", "tree:b_00000001"]
        );
        assert_eq!(governing, [r#""b_00000001""#]);
        assert_eq!(modes(&targets.tree_locks()), ["tree:b_00000001 KeyShare"]);
        assert_eq!(
            modes(&targets.locks()),
            [
                "acct:John Doe/overlay/b_00000001 NoKeyUpdate",
                "tree:b_00000001 NoKeyUpdate"
            ]
        );
    }
}
