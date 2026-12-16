use std::collections::BTreeMap;

use sync_core::clock::EpochMs;
use sync_core::id::{ScopeKey, ScopePlace, TreeId};
use sync_core::record::LifeState;
use sync_server::ports::store::{ScopeHead, ScopeState, Stored};

use crate::import::errors::{ImportFault, ImportRule};

// The trees an import holds, the records that govern them and the overlays over them, each read apart from
// the others: a tree stands after every scope of an account.
#[derive(Default)]
pub struct ImportedTrees {
    trees: BTreeMap<ScopeKey, TreeScope>,
    records: BTreeMap<ScopeKey, TreeRecord>,
    overlays: Vec<OverlayScope>,
}

struct TreeScope {
    line: u64,
    governing_scope: ScopeKey,
    state: ScopeState,
}

struct TreeRecord {
    line: u64,
    name: Box<str>,
    scope: ScopeKey,
    life: LifeState,
}

struct OverlayScope {
    line: u64,
    key: ScopeKey,
    tree: ScopeKey,
    state: ScopeState,
}

impl ImportedTrees {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn read_head(&mut self, line: u64, head: &ScopeHead) {
        let state = head.state();
        match head.key().place() {
            ScopePlace::Product { .. } => {}
            ScopePlace::Tree(_) => {
                let Some(governor) = head.governor() else {
                    unreachable!("a tree's head names the record that governs it");
                };
                let tree = TreeScope {
                    line,
                    governing_scope: governor.scope().clone(),
                    state,
                };
                self.trees.insert(head.key().clone(), tree);
            }
            ScopePlace::Overlay { tree, .. } => self.overlays.push(OverlayScope {
                line,
                key: head.key().clone(),
                tree: ScopeKey::tree(&tree),
                state,
            }),
        }
    }

    // A record of the type that governs: the tree it governs bears its id.
    pub fn read_record(&mut self, line: u64, scope: &ScopeKey, name: &str, read: &Stored) {
        let id = read.id().to_json();
        let Some(tree) = id.as_str().and_then(|id| TreeId::new(id).ok()) else {
            return;
        };

        let record = TreeRecord {
            line,
            name: name.into(),
            scope: scope.clone(),
            life: LifeState::new(read.record().lattices().life()),
        };
        self.records.insert(ScopeKey::tree(&tree), record);
    }

    // A tree lives as long as its record and dies with it, and its overlays die at the moment it does. A
    // dead record may have no tree: a delete of an id never seen leaves one.
    pub fn find_faults(&self) -> Vec<ImportFault> {
        let mut faults = Vec::new();

        for (key, tree) in &self.trees {
            let fault = |rule| ImportFault::new(tree.line, rule).in_scope(key);
            let record = self.records.get(key);
            let Some(record) = record.filter(|record| record.scope == tree.governing_scope) else {
                let governing_scope = tree.governing_scope.clone();
                faults.push(fault(ImportRule::TreeUngoverned { governing_scope }));
                continue;
            };

            let tree_lives = Self::death(tree.state).is_none();
            if tree_lives != (record.life == LifeState::Alive) {
                faults.push(fault(ImportRule::TreeOutlived {
                    tree: tree.state.name(),
                    record: record.life.name(),
                }));
            }
        }

        for (tree, record) in &self.records {
            if record.life == LifeState::Alive && !self.trees.contains_key(tree) {
                let fault = ImportFault::new(record.line, ImportRule::RecordTreeless);
                faults.push(fault.in_scope(&record.scope).in_record(&record.name));
            }
        }

        for overlay in &self.overlays {
            let fault = |rule| ImportFault::new(overlay.line, rule).in_scope(&overlay.key);
            let Some(tree) = self.trees.get(&overlay.tree) else {
                faults.push(fault(ImportRule::OverlayTreeless));
                continue;
            };

            let overlay_death = Self::death(overlay.state);
            let tree_death = Self::death(tree.state);
            if overlay_death != tree_death {
                faults.push(fault(ImportRule::OverlayOutlived {
                    overlay: overlay_death,
                    tree: tree_death,
                }));
            }
        }
        faults
    }

    // When a scope died, its rows since purged or not.
    pub fn death(state: ScopeState) -> Option<EpochMs> {
        match state {
            ScopeState::Alive => None,
            ScopeState::Dead { at } | ScopeState::Purged { at } => Some(at),
        }
    }
}
