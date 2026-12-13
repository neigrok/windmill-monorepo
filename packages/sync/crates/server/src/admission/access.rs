use std::collections::BTreeSet;

use sync_core::declarations::commands::ArgumentKind;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ScopeKey, ScopePlace, TreeId};

use crate::admission::shape::Intent;
use crate::admission::working::Working;
use crate::ports::product::Origin;
use crate::ports::store::{LockMode, ScopeHead, ScopeLocks, ScopeState};
use crate::refusal::{Refusal, RefusalCode};

// Step 3.4: an overlay intent holds its tree's row in the one mode only a death conflicts with.
pub fn tree_locks(intent: &Intent) -> Option<ScopeLocks> {
    let ScopePlace::Overlay { tree, .. } = intent.scope().place() else {
        return None;
    };

    let mut locks = ScopeLocks::new();
    locks.lock(tree_key(&tree), LockMode::KeyShare);
    Some(locks)
}

// Step 3.5: the scope to write, a created product or readable overlay, and argument trees shared.
pub fn scope_locks(
    registry: &Registry,
    intent: &Intent,
    caller: &AccountId,
    tree: Option<&ScopeHead>,
) -> ScopeLocks {
    let mut locks = ScopeLocks::new();
    match intent.scope().place() {
        ScopePlace::Product { account, product } => {
            locks.create(ScopeHead::product(account, product), LockMode::NoKeyUpdate);
        }
        ScopePlace::Overlay {
            account,
            tree: tree_id,
        } => {
            let readable = tree.is_some_and(|tree| Reader::new(caller).reads(tree));
            if readable {
                locks.create(ScopeHead::overlay(account, tree_id), LockMode::NoKeyUpdate);
            } else {
                locks.lock(intent.scope().clone(), LockMode::NoKeyUpdate);
            }
        }
        ScopePlace::Tree(_) => locks.lock(intent.scope().clone(), LockMode::NoKeyUpdate),
    }

    let Some(command) = intent.command() else {
        return locks;
    };
    let declared = registry.command(command.id());
    for argument in declared.arguments() {
        let ArgumentKind::Ref(target) = argument.kind() else {
            continue;
        };
        let governs = registry.types().get(target.index()).is_some_and(|target| target.governs());
        let named = command.args().get(argument.name()).and_then(|value| value.as_str());
        let tree = named.and_then(|named| TreeId::new(named).ok());
        if let (true, Some(tree)) = (governs, tree) {
            locks.lock(tree_key(&tree), LockMode::Share);
        }
    }
    locks
}

// Step 3.7: the scope's access answer for the caller, then the origin rules of its types and command.
pub fn refuse(
    registry: &Registry,
    working: &Working,
    caller: &AccountId,
    origin: &Origin,
) -> Result<(), Refusal> {
    let intent = working.intent();
    let reader = Reader::new(caller);
    match intent.scope().place() {
        ScopePlace::Product { .. } => {}
        ScopePlace::Tree(tree) => {
            let tree = reader.tree(working.head(&tree_key(&tree)))?;
            if tree.owner() != caller {
                return Err(Refusal::new(RefusalCode::Forbidden));
            }
        }
        ScopePlace::Overlay { tree, .. } => {
            reader.tree(working.head(&tree_key(&tree)))?;
        }
    }

    let from_server = match origin {
        Origin::Replica { .. } => false,
        Origin::Server { .. } => true,
    };
    let admits_origin = |replica: bool, server: bool| if from_server { server } else { replica };

    let excluded = intent.deltas().iter().any(|delta| {
        let origins = delta.type_decl().origins();
        !admits_origin(origins.replica(), origins.server())
    });
    if excluded {
        return Err(Refusal::new(RefusalCode::Forbidden));
    }

    let Some(command) = intent.command() else {
        return Ok(());
    };
    let declared = registry.command(command.id());
    let internal = declared.server_internal() && !from_server;
    let origins = declared.origins();
    if internal || !admits_origin(origins.replica(), origins.server()) {
        return Err(Refusal::new(RefusalCode::Forbidden));
    }
    Ok(())
}

// Step 8's answer for one target: the caller's own, alive, an overlay's tree readable; absent waits.
pub fn refuse_target(
    working: &Working,
    caller: &AccountId,
    target: &ScopeKey,
) -> Result<(), Refusal> {
    let own = match target.place() {
        ScopePlace::Product { account, .. } | ScopePlace::Overlay { account, .. } => {
            account == *caller
        }
        ScopePlace::Tree(_) => true,
    };
    if !own {
        return Err(Refusal::new(RefusalCode::Forbidden));
    }

    if let Some(head) = working.head(target) {
        if head.owner() != caller {
            return Err(Refusal::new(RefusalCode::Forbidden));
        }
        if let ScopeState::Dead { .. } = head.state() {
            return Err(Refusal::new(RefusalCode::ScopeDead));
        }
    }

    if let ScopePlace::Overlay { tree, .. } = target.place() {
        Reader::new(caller).tree(working.head(&tree_key(&tree)))?;
    }
    Ok(())
}

// After the joins: a declared target that no scope holds, nor this intent's governing create made.
pub fn refuse_absent_targets(
    working: &Working,
    declared: &BTreeSet<ScopeKey>,
) -> Result<(), Refusal> {
    let absent = declared.iter().any(|target| working.head(target).is_none());
    if absent {
        return Err(Refusal::new(RefusalCode::NotFound));
    }

    Ok(())
}

// D-4 for one caller: who reads a tree, and what a tree it cannot read answers.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'c> {
    caller: &'c AccountId,
}

impl<'c> Reader<'c> {
    pub fn new(caller: &'c AccountId) -> Self {
        Self { caller }
    }

    // Its owner reads an alive tree, and so does everyone once the tree is open.
    pub fn reads(&self, tree: &ScopeHead) -> bool {
        let alive = match tree.state() {
            ScopeState::Alive => true,
            ScopeState::Dead { .. } => false,
        };
        alive && (tree.owner() == self.caller || tree.open())
    }

    // A tree, or `not-found` when absent or unread, and `scope-dead` to its owner once dead.
    pub fn tree<'h>(&self, tree: Option<&'h ScopeHead>) -> Result<&'h ScopeHead, Refusal> {
        let Some(tree) = tree else {
            return Err(Refusal::new(RefusalCode::NotFound));
        };

        let dead = match tree.state() {
            ScopeState::Alive => false,
            ScopeState::Dead { .. } => true,
        };
        if dead && tree.owner() == self.caller {
            return Err(Refusal::new(RefusalCode::ScopeDead));
        }
        if !self.reads(tree) {
            return Err(Refusal::new(RefusalCode::NotFound));
        }
        Ok(tree)
    }
}

pub fn tree_key(tree: &TreeId) -> ScopeKey {
    ScopeKey::named(&ScopePlace::Tree(tree.clone()))
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::ProductName;
    use sync_core::json::Json;

    use super::*;
    use crate::admission::shape;
    use crate::ports::store::HeldScope;

    #[test]
    fn a_tree_reads_to_its_owner_while_alive_to_everyone_once_open_and_answers_scope_dead_to_its_owner_alone()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let governing = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let tree = ScopeHead::tree(
            TreeId::new("tree0001").unwrap(),
            john.clone(),
            governing.key().clone(),
            registry.type_decl("board").unwrap().id(),
        )
        .unwrap();
        let open = tree.clone().with_open(true);
        let dead = open.clone().killed(EpochMs::new(5_000).unwrap());

        let to_john = Reader::new(&john);
        let to_jane = Reader::new(&jane);
        let answers = [
            to_john.tree(Some(&tree)).map(ScopeHead::open),
            to_jane.tree(Some(&tree)).map(ScopeHead::open),
            to_jane.tree(Some(&open)).map(ScopeHead::open),
            to_john.tree(Some(&dead)).map(ScopeHead::open),
            to_jane.tree(Some(&dead)).map(ScopeHead::open),
            to_jane.tree(None).map(ScopeHead::open),
        ];

        let not_found = Refusal::new(RefusalCode::NotFound);
        let scope_dead = Refusal::new(RefusalCode::ScopeDead);
        assert_eq!(
            answers,
            [
                Ok(false),
                Err(not_found.clone()),
                Ok(true),
                Err(scope_dead),
                Err(not_found.clone()),
                Err(not_found),
            ]
        );
    }

    #[test]
    fn a_target_is_refused_unless_the_callers_own_and_alive_and_an_absent_one_waits_for_a_created_tree()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let board = registry.type_decl("board").unwrap().id();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let johns_product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let janes_product = ScopeHead::product(jane.clone(), ProductName::new("probe").unwrap());
        let tree = |id: &str, owner: &AccountId, governing: &ScopeHead| {
            ScopeHead::tree(
                TreeId::new(id).unwrap(),
                owner.clone(),
                governing.key().clone(),
                board,
            )
            .unwrap()
        };
        let johns_tree = tree("b_00000001", &john, &johns_product);
        let janes_tree = tree("b_00000002", &jane, &janes_product);
        let johns_dead_tree =
            tree("b_00000003", &john, &johns_product).killed(EpochMs::new(5_000).unwrap());
        let created_tree = tree("b_00000004", &john, &johns_product);
        let overlay_of_janes = ScopeHead::overlay(john.clone(), TreeId::new("b_00000002").unwrap());

        let intent = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
                "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
        )
        .unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = shape::check(
            &registry,
            &john,
            &Origin::Server { request: None },
            &intent,
            server_now,
        )
        .unwrap();
        let locked = [&johns_product, &johns_tree, &janes_tree, &johns_dead_tree];
        let locked = locked.map(|head| HeldScope::new(head.clone(), false)).to_vec();
        let working = Working::new(intent, server_now).with_locked(locked);

        let targets = [
            johns_tree.key(),
            janes_tree.key(),
            johns_dead_tree.key(),
            overlay_of_janes.key(),
            janes_product.key(),
            created_tree.key(),
        ];
        let answers = targets.map(|target| refuse_target(&working, &john, target));
        let declared = BTreeSet::from([created_tree.key().clone()]);
        let before_created = refuse_absent_targets(&working, &declared);
        let working = working.with_created_tree(created_tree.clone());
        let after_created = refuse_absent_targets(&working, &declared);

        let forbidden = Refusal::new(RefusalCode::Forbidden);
        assert_eq!(
            answers,
            [
                Ok(()),
                Err(forbidden.clone()),
                Err(Refusal::new(RefusalCode::ScopeDead)),
                Err(Refusal::new(RefusalCode::NotFound)),
                Err(forbidden),
                Ok(()),
            ]
        );
        assert_eq!(
            [before_created, after_created],
            [Err(Refusal::new(RefusalCode::NotFound)), Ok(())]
        );
    }
}
