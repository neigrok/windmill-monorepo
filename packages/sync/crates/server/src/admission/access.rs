use sync_core::declarations::commands::ArgumentKind;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ScopeKey, ScopePlace, TreeId};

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
