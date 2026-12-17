use sync_core::declarations::registry::Registry;
use sync_core::id::{ScopeKey, ScopePlace};

use crate::access::{Readable, Writable};
use crate::admission::shape::Intent;
use crate::admission::working::Working;
use crate::ports::product::Origin;
use crate::ports::store::{LockMode, ScopeLocks};
use crate::refusal::{Refusal, RefusalCode};

// One step's locks on scopes, in two passes, each ascending and each scope in the strongest mode asked of it. Step 8
// puts every tree in the first, as a death locks a tree before its overlays; step 3.5 only an overlay's tree.
#[derive(Debug, Default, PartialEq)]
pub struct ScopePasses {
    trees: ScopeLocks,
    scopes: ScopeLocks,
}

impl ScopePasses {
    // Trees an inverse may kill, held as their death holds them; scopes to write, an overlay's tree guarded; and
    // others of the caller's whose rows must stay still.
    pub fn new(dying: &[Writable], written: &[Writable], kept: &[Writable]) -> Self {
        let kills = dying.iter().map(|tree| (tree, LockMode::Update));
        let writes = written.iter().map(|scope| (scope, LockMode::NoKeyUpdate));
        let keeps = kept.iter().map(|scope| (scope, LockMode::Share));

        let mut trees = ScopeLocks::new();
        let mut scopes = ScopeLocks::new();
        for (scope, mode) in kills.chain(writes).chain(keeps) {
            let pass = match scope.scope().place() {
                ScopePlace::Tree(_) => &mut trees,
                ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => &mut scopes,
            };
            pass.lock(scope, mode);
        }
        for tree in written.iter().filter_map(Writable::overlaid_tree) {
            trees.guard(&tree);
        }

        Self { trees, scopes }
    }

    pub fn in_order(&self) -> [&ScopeLocks; 2] {
        [&self.trees, &self.scopes]
    }
}

// Step 3's judgement of an intent, by what its working set knows: as read before anything is locked, and
// again as locked. What it clears is all the step may lock: the scope to write, and the argument trees its caller
// reads. One the caller cannot read is absent, so nothing waits for it.
pub struct Clearance {
    scope: Writable,
    argument_trees: Vec<Readable>,
}

impl Clearance {
    // The scope's access answer for the caller, then the origin rules of the intent's types and command.
    pub fn new(registry: &Registry, working: &Working, origin: &Origin) -> Result<Self, Refusal> {
        let intent = working.intent();
        let scope = working.scopes().writable(intent.scope())?;

        let from_server = match origin {
            Origin::Replica { .. } => false,
            Origin::Server { .. } => true,
        };
        let admits_origin =
            |replica: bool, server: bool| if from_server { server } else { replica };

        let excluded = intent.deltas().iter().any(|delta| {
            let origins = delta.type_decl().origins();
            !admits_origin(origins.replica(), origins.server())
        });
        if excluded {
            return Err(Refusal::new(RefusalCode::Forbidden));
        }

        if let Some(command) = intent.command() {
            let declared = registry.command(command.id());
            let internal = declared.server_internal() && !from_server;
            let origins = declared.origins();
            if internal || !admits_origin(origins.replica(), origins.server()) {
                return Err(Refusal::new(RefusalCode::Forbidden));
            }
        }

        let trees = intent.argument_trees().iter();
        let readable = trees.filter_map(|tree| working.scopes().readable(tree));
        Ok(Self {
            scope,
            argument_trees: readable.collect(),
        })
    }

    pub fn scope(&self) -> &Writable {
        &self.scope
    }

    // Step 3.5: the scope to write, inserted when it is an absent product or overlay, and the argument trees read.
    pub fn passes(&self) -> ScopePasses {
        let mut trees = ScopeLocks::new();
        if let Some(tree) = self.scope.overlaid_tree() {
            trees.guard(&tree);
        }

        let mut scopes = ScopeLocks::new();
        scopes.create(&self.scope, LockMode::NoKeyUpdate);
        for tree in &self.argument_trees {
            scopes.read(tree);
        }

        ScopePasses { trees, scopes }
    }
}

// §6.3: a built intent writes the scope its builder opened, and names only trees step 3 judged for it.
pub fn refuse_built(opened: &Intent, built: &Intent) -> Result<(), Refusal> {
    let mut trees = built.argument_trees().iter();
    let judged = trees.all(|tree| {
        opened.argument_trees().contains(tree) || *opened.scope() == ScopeKey::tree(tree)
    });
    if built.scope() != opened.scope() || !judged {
        return Err(Refusal::new(RefusalCode::Invalid));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::id::{AccountId, ScopeRef, TreeId};
    use sync_core::json::Json;

    use super::*;
    use crate::admission::shape;
    use crate::ports::call::Initial;
    use crate::ports::store::ScopeHead;

    #[test]
    fn a_built_intent_names_trees_its_opening_judged_its_own_scope_among_them() {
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
        let its_own = refuse_built(&bare, &opened("tree/b_00000001", &oak));
        let another = refuse_built(&bare, &opened("tree/b_00000001", &elm));
        let another_scope = refuse_built(&bare, &opened("tree/b_00000002", &[]));

        let opens_elm = opened("tree/b_00000001", &elm);
        let declared = refuse_built(&opens_elm, &opened("tree/b_00000001", &elm));

        let invalid = Err(Refusal::new(RefusalCode::Invalid));
        assert_eq!([its_own, declared], [Ok(()), Ok(())]);
        assert_eq!([another, another_scope], [invalid.clone(), invalid]);
    }

    #[test]
    fn step_three_asks_for_the_scope_its_caller_writes_and_the_argument_trees_it_reads_and_no_other()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let governor = registry.governor().unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let server = Origin::Server { request: None };
        let server_now = EpochMs::new(1_000_000).unwrap();

        let tree = |id: &str, owner: &AccountId| {
            let product = ScopeKey::parse(&format!("acct:{}/probe", owner.as_str())).unwrap();
            ScopeHead::tree(TreeId::new(id).unwrap(), owner.clone(), product, governor).unwrap()
        };
        let heads = vec![
            tree("b_00000001", &john),
            tree("b_00000002", &jane),
            tree("b_00000003", &jane).with_open(true),
            tree("b_00000004", &john).killed(EpochMs::new(5_000).unwrap()),
        ];
        let known: Vec<ScopeKey> = heads.iter().map(|head| head.key().clone()).collect();
        let arguments = [
            "b_00000001",
            "b_00000002",
            "b_00000003",
            "b_00000004",
            "b_00000005",
        ];
        let arguments = arguments.map(|tree| TreeId::new(tree).unwrap());

        let asked = |scope: &str, trees: &[TreeId]| {
            let scope = ScopeRef::new(scope).unwrap();
            let initial = Initial::Scope {
                scope: &scope,
                trees,
            };
            let intent = shape::open(&registry, &john, &server, &initial, server_now).unwrap();
            let working = Working::new(&john, intent, server_now).with_seen(&known, heads.clone());
            let cleared = Clearance::new(&registry, &working, &server);
            let passes = cleared.map_err(|refusal| refusal.code().name().to_string())?.passes();
            let locks = passes.in_order().into_iter().flat_map(|pass| pass.locks());
            let locks = locks.map(|(scope, lock)| {
                let creates = if lock.created().is_some() {
                    " created"
                } else {
                    ""
                };
                format!("{scope} {:?}{creates}", lock.mode())
            });
            Ok::<Vec<String>, String>(locks.collect())
        };

        assert_eq!(
            [
                asked("self/probe", &arguments),
                asked("tree/b_00000001", &[]),
                asked("self/overlay/b_00000003", &[]),
            ],
            [
                Ok(vec![
                    "acct:John Doe/probe NoKeyUpdate created".to_string(),
                    "tree:b_00000001 Share".to_string(),
                    "tree:b_00000003 Share".to_string(),
                ]),
                Ok(vec!["tree:b_00000001 NoKeyUpdate".to_string()]),
                Ok(vec![
                    "tree:b_00000003 KeyShare".to_string(),
                    "acct:John Doe/overlay/b_00000003 NoKeyUpdate created".to_string(),
                ]),
            ]
        );
        assert_eq!(
            [
                asked("tree/b_00000002", &[]),
                asked("tree/b_00000003", &[]),
                asked("tree/b_00000004", &[]),
                asked("tree/b_00000005", &[]),
                asked("self/overlay/b_00000002", &[]),
                asked("self/overlay/b_00000004", &[]),
            ],
            [
                "not-found",
                "forbidden",
                "scope-dead",
                "not-found",
                "not-found",
                "scope-dead"
            ]
            .map(|code| Err(code.to_string()))
        );
    }
}
