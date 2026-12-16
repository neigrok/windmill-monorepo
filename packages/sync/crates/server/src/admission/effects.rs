use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordId, RecordKey, ScopeKey, ScopePlace, TreeId};
use sync_core::json::Json;

use crate::access::Reader;
use crate::admission::working::Working;
use crate::ports::inverse::Evidence;
use crate::ports::product::Declared;
use crate::ports::store::{LockMode, ScopeHead, ScopeLocks};
use crate::refusal::{Refusal, RefusalCode};

// Step 8: the scopes beyond its own an intent's rules and command declare, its effects' only reach. An
// inverse also holds still those of its evidence's that its caller owns, and knows which trees are absent.
#[derive(Default)]
pub struct Targets {
    scopes: BTreeSet<ScopeKey>,
    owned: BTreeSet<ScopeKey>,
    absent: BTreeSet<ScopeKey>,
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
        Self {
            scopes,
            owned: BTreeSet::new(),
            absent: BTreeSet::new(),
        }
    }

    // §6.4: an inverse's targets by what it saw before it locks. Only a head that was read lets a scope of
    // its evidence in, and only its caller's own; a target's tree it did not see is one no lock asks for.
    pub fn with_seen(self, working: &Working, evidence: &Evidence, caller: &AccountId) -> Self {
        let reader = Reader::new(Some(caller));
        let named = evidence.scopes();
        let owned = working.seen().values().filter(|head| reader.owns(head));
        let owned = owned.map(ScopeHead::key).filter(|scope| named.contains(*scope));

        let trees = self.scopes.iter().filter_map(|scope| scope.place().tree().map(ScopeKey::tree));
        let absent = trees.filter(|tree| working.known_head(tree).is_none());
        Self {
            owned: owned.cloned().collect(),
            absent: absent.collect(),
            ..self
        }
    }

    // Every scope an inverse reads before it locks: its targets, those its evidence names, and their trees.
    pub fn scopes_to_see(&self, evidence: &Evidence) -> BTreeSet<ScopeKey> {
        let named = &self.scopes | &evidence.scopes();
        let trees = named.iter().filter_map(|scope| scope.place().tree().map(ScopeKey::tree));
        let trees: BTreeSet<ScopeKey> = trees.collect();
        &named | &trees
    }

    pub fn scopes(&self) -> &BTreeSet<ScopeKey> {
        &self.scopes
    }

    // Whether a target is the tree or an overlay of it, whose tree is held with it.
    pub fn names(&self, tree: &TreeId) -> bool {
        self.scopes.iter().any(|target| target.place().tree() == Some(tree))
    }

    // Each target tree's governing id, locked first so an absent tree races no owner's create.
    pub fn governing_ids(&self, registry: &Registry) -> Vec<RecordKey> {
        let Some(governor) = registry.governor() else {
            return Vec::new();
        };

        let governing: BTreeSet<RecordKey> = self
            .scopes
            .iter()
            .filter_map(|scope| {
                let place = scope.place();
                let id = RecordId::new(&Json::String(place.tree()?.as_str().into())).ok()?;
                Some(RecordKey::new(governor, id))
            })
            .collect();
        governing.into_iter().collect()
    }

    // Each overlay's tree, held in the one mode only a death conflicts with, ahead of its overlay: a
    // target's, and an evidence overlay's where the pass that follows locks that tree too.
    pub fn tree_locks(&self) -> ScopeLocks {
        let mut locks = ScopeLocks::new();
        for scope in self.scopes.union(&self.owned) {
            let ScopePlace::Overlay { tree, .. } = scope.place() else {
                continue;
            };

            let tree = ScopeKey::tree(&tree);
            let is_locked = self.scopes.contains(&tree) || self.owned.contains(&tree);
            let is_guarded = is_locked || self.scopes.contains(scope);
            if is_guarded && !self.absent.contains(&tree) {
                locks.lock(tree, LockMode::KeyShare);
            }
        }
        locks
    }

    // Every target in the mode a write takes, and the caller's own evidence in the mode that holds its rows
    // still, the stronger where both name one, in one ascending pass after the trees.
    pub fn locks(&self) -> ScopeLocks {
        let mut locks = ScopeLocks::new();
        for target in self.scopes.difference(&self.absent) {
            locks.lock(target.clone(), LockMode::NoKeyUpdate);
        }
        for scope in &self.owned {
            locks.lock(scope.clone(), LockMode::Share);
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
    use crate::ports::store::HeldScope;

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

    #[test]
    fn an_inverse_locks_the_evidence_its_caller_owns_and_nothing_else_that_only_its_evidence_names()
    {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let board = registry.type_decl("board").unwrap().id();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let origin = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let tree = |id: &str, owner: &AccountId| {
            let governing = ScopeHead::product(owner.clone(), ProductName::new("probe").unwrap());
            let id = TreeId::new(id).unwrap();
            ScopeHead::tree(id, owner.clone(), governing.key().clone(), board).unwrap()
        };
        let overlay = |id: &str| ScopeHead::overlay(john.clone(), TreeId::new(id).unwrap());
        let johns_target = tree("b_00000001", &john);
        let absent_target = tree("b_00000002", &john);
        let janes_private_target = tree("b_00000003", &jane);
        let johns_tree = tree("b_00000004", &john);
        let janes_open_tree = tree("b_00000005", &jane).with_open(true);
        let janes_private_tree = tree("b_00000006", &jane);
        let johns_unnamed_tree = tree("b_00000007", &john);
        let johns_unnamed_target = tree("b_00000008", &john);

        let evidence = Json::parse(
            br#"{"expectedEpoch": "ep-1",
                "ownedFields": [
                    {"target": {"scope": "tree/b_00000004", "t": "meta", "id": "meta", "slot": {"kind": "field", "name": "title"}},
                     "version": {"kind": "stamp", "stamp": "1000:0:srv"}},
                    {"target": {"scope": "self/probe", "t": "card", "id": "card0001", "slot": {"kind": "field", "name": "title"}},
                     "version": {"kind": "stamp", "stamp": "1000:0:srv"}}],
                "unchangedCreatedRecords": [],
                "unchangedCreatedScopes": [{"scope": "tree/b_00000001", "seq": 1}, {"scope": "tree/b_00000005", "seq": 1},
                    {"scope": "tree/b_00000006", "seq": 1}, {"scope": "self/overlay/b_00000004", "seq": 1},
                    {"scope": "self/overlay/b_00000005", "seq": 1}, {"scope": "self/overlay/b_00000007", "seq": 1},
                    {"scope": "self/overlay/b_00000008", "seq": 1}]}"#,
        )
        .unwrap();
        let evidence = Evidence::parse(&registry, &john, &evidence).unwrap();
        let declared = Declared::new(BTreeSet::from([
            johns_target.key().clone(),
            absent_target.key().clone(),
            janes_private_target.key().clone(),
            overlay("b_00000003").key().clone(),
            johns_unnamed_target.key().clone(),
        ]));
        let targets = Targets::new(origin.key(), &[declared]);

        let intent = Json::parse(
            br#"{"scope": "self/probe", "cmd": {"name": "probe.capture", "args": {}}}"#,
        )
        .unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        let server = Origin::Server { request: None };
        let intent = shape::check(&registry, &john, &server, &intent, server_now).unwrap();
        let seen = vec![
            johns_target,
            janes_private_target,
            johns_tree,
            janes_open_tree,
            janes_private_tree,
            johns_unnamed_tree,
            johns_unnamed_target,
            overlay("b_00000003"),
            overlay("b_00000004"),
            overlay("b_00000005"),
            overlay("b_00000007"),
            overlay("b_00000008"),
        ];
        let working = Working::new(intent, server_now)
            .with_locked(vec![HeldScope::new(origin, false)])
            .with_seen(seen)
            .without_unreadable_trees(&john);
        let targets = targets.with_seen(&working, &evidence, &john);

        let modes = |locks: &ScopeLocks| -> Vec<String> {
            let locks = locks.locks().iter();
            locks.map(|(scope, lock)| format!("{scope} {:?}", lock.mode())).collect()
        };
        let governing = targets.governing_ids(&registry);
        let governing: Vec<&str> =
            governing.iter().map(|key| key.id().canonical().as_str()).collect();
        assert_eq!(
            governing,
            [
                r#""b_00000001""#,
                r#""b_00000002""#,
                r#""b_00000003""#,
                r#""b_00000008""#
            ]
        );
        assert_eq!(
            modes(&targets.tree_locks()),
            ["tree:b_00000004 KeyShare", "tree:b_00000008 KeyShare"]
        );
        assert_eq!(
            modes(&targets.locks()),
            [
                "acct:John Doe/overlay/b_00000003 NoKeyUpdate",
                "acct:John Doe/overlay/b_00000004 Share",
                "acct:John Doe/overlay/b_00000005 Share",
                "acct:John Doe/overlay/b_00000007 Share",
                "acct:John Doe/overlay/b_00000008 Share",
                "tree:b_00000001 NoKeyUpdate",
                "tree:b_00000004 Share",
                "tree:b_00000008 NoKeyUpdate"
            ]
        );
    }
}
