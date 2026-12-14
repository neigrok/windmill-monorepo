use std::collections::BTreeSet;

use sync_core::declarations::commands::ArgumentKind;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ScopeKey, ScopePlace, TreeId};

use crate::access::Reader;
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
    locks.lock(ScopeKey::tree(&tree), LockMode::KeyShare);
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
            let readable = tree.is_some_and(|tree| Reader::new(Some(caller)).reads(tree));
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
            locks.lock(ScopeKey::tree(&tree), LockMode::Share);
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
    let reader = Reader::new(Some(caller));
    match intent.scope().place() {
        ScopePlace::Product { .. } => {}
        ScopePlace::Tree(tree) => {
            let tree = reader.tree(working.head(&ScopeKey::tree(&tree))).admitted()?;
            if tree.owner() != caller {
                return Err(Refusal::new(RefusalCode::Forbidden));
            }
        }
        ScopePlace::Overlay { tree, .. } => {
            reader.tree(working.head(&ScopeKey::tree(&tree))).admitted()?;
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
        Reader::new(Some(caller)).tree(working.head(&ScopeKey::tree(&tree))).admitted()?;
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
