use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ScopeKey, ScopePlace};

use crate::access::Reader;
use crate::admission::shape::Intent;
use crate::admission::working::Working;
use crate::ports::product::Origin;
use crate::ports::store::{LockMode, ScopeHead, ScopeLocks};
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
pub fn scope_locks(intent: &Intent, caller: &AccountId, tree: Option<&ScopeHead>) -> ScopeLocks {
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

    for tree in intent.argument_trees() {
        locks.lock(ScopeKey::tree(tree), LockMode::Share);
    }
    locks
}

// §6.3: a built intent writes the scope its builder opened, and names only trees step 3.5 held for it.
pub fn refuse_built(opened: &Intent, held: &ScopeLocks, built: &Intent) -> Result<(), Refusal> {
    let mut trees = built.argument_trees().iter().map(ScopeKey::tree);
    let holds_trees = trees.all(|tree| held.locks().contains_key(&tree));
    if built.scope() != opened.scope() || !holds_trees {
        return Err(Refusal::new(RefusalCode::Invalid));
    }
    Ok(())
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
            reader.owned_tree(working.head(&ScopeKey::tree(&tree)))?;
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

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::id::{ScopeRef, TreeId};
    use sync_core::json::Json;

    use super::*;
    use crate::admission::shape;
    use crate::ports::call::Initial;

    #[test]
    fn a_built_intent_names_trees_its_opening_holds_its_own_scope_among_them() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let server = Origin::Server { request: None };
        let opened = |scope: &str, trees: &[TreeId]| {
            let scope = ScopeRef::new(scope).unwrap();
            let initial = Initial::Scope {
                scope: &scope,
                trees,
            };
            let server_now = EpochMs::new(1_000_000).unwrap();
            shape::open(&registry, &john, &server, &initial, server_now).unwrap()
        };
        let oak = [TreeId::new("b_00000001").unwrap()];
        let elm = [TreeId::new("b_00000002").unwrap()];

        let bare = opened("tree/b_00000001", &[]);
        let held = scope_locks(&bare, &john, None);
        let its_own = refuse_built(&bare, &held, &opened("tree/b_00000001", &oak));
        let another = refuse_built(&bare, &held, &opened("tree/b_00000001", &elm));
        let another_scope = refuse_built(&bare, &held, &opened("tree/b_00000002", &[]));

        let opens_elm = opened("tree/b_00000001", &elm);
        let held = scope_locks(&opens_elm, &john, None);
        let declared = refuse_built(&opens_elm, &held, &opened("tree/b_00000001", &elm));

        let invalid = Err(Refusal::new(RefusalCode::Invalid));
        assert_eq!([its_own, declared], [Ok(()), Ok(())]);
        assert_eq!([another, another_scope], [invalid.clone(), invalid]);
    }
}
