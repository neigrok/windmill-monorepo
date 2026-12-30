use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::errors::{Refusal, RootWrite};
use crate::ids::TreeId;
use crate::intent::RecordWrites;
use crate::records::{Life, Parent, Tree};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branches {
    trees: BTreeMap<TreeId, Tree>,
    alive_children: BTreeMap<TreeId, Vec<TreeId>>,
    alive_owned: BTreeMap<Parent, Vec<TreeId>>,
}

impl Branches {
    pub const MAX_DEPTH: usize = 8;

    pub fn new(trees: Vec<&Tree>) -> Branches {
        let trees_by_id = trees.into_iter().map(|tree| (tree.id(), tree.clone())).collect();

        Branches::indexed(trees_by_id)
    }

    pub fn with_writes(self, written: &RecordWrites<Tree>) -> Branches {
        if written.is_empty() {
            return self;
        }

        let mut trees = self.trees;
        for write in written.writes() {
            let landed = write.onto(trees.get(&write.record().id()));
            trees.insert(landed.id(), landed);
        }

        Branches::indexed(trees)
    }

    fn indexed(trees: BTreeMap<TreeId, Tree>) -> Branches {
        let mut alive_children: BTreeMap<TreeId, Vec<TreeId>> = BTreeMap::new();
        let mut alive_owned: BTreeMap<Parent, Vec<TreeId>> = BTreeMap::new();
        for tree in trees.values().filter(|tree| tree.present()) {
            if let Some(place) = tree.parent() {
                alive_children.entry(place.tree()).or_default().push(tree.id());
                alive_owned.entry(place.clone()).or_default().push(tree.id());
            }
        }

        Branches {
            trees,
            alive_children,
            alive_owned,
        }
    }

    pub fn trees(&self) -> Vec<&Tree> {
        self.trees.values().collect()
    }

    pub fn tree(&self, id: TreeId) -> Option<&Tree> {
        self.trees.get(&id)
    }

    pub fn owned_by(&self, place: &Parent) -> Vec<TreeId> {
        self.alive_owned.get(place).cloned().unwrap_or_default()
    }

    pub fn under(&self, tree: TreeId) -> Vec<TreeId> {
        let mut found = Vec::new();
        let mut seen = BTreeSet::from([tree]);
        let mut holders = VecDeque::from([tree]);
        while let Some(holder) = holders.pop_front() {
            for &child in self.alive_children.get(&holder).into_iter().flatten() {
                if seen.insert(child) {
                    found.push(child);
                    holders.push_back(child);
                }
            }
        }

        found
    }

    pub fn hanging_from(&self, place: &Parent) -> Vec<TreeId> {
        self.owned_by(place)
            .into_iter()
            .flat_map(|owned| [owned].into_iter().chain(self.under(owned)))
            .collect()
    }

    pub fn depth(&self, tree: TreeId) -> usize {
        let mut depth = 0;
        let mut place = self.tree(tree).and_then(Tree::parent);
        while let Some(holder) = place {
            if depth > Branches::MAX_DEPTH + 1 {
                break;
            }

            depth += 1;
            place = self.tree(holder.tree()).and_then(Tree::parent);
        }

        depth
    }

    pub fn refuse_subtree(&self, tree: &Tree, write: RootWrite) -> Result<(), Refusal> {
        let Some(place) = tree.parent() else {
            return Ok(());
        };

        Err(Refusal::NotARoot {
            tree: tree.id(),
            place: place.clone(),
            root: self.root(place.tree()),
            write,
        })
    }

    pub fn root(&self, tree: TreeId) -> TreeId {
        let mut root = tree;
        for _ in 0..=Branches::MAX_DEPTH + 1 {
            let Some(place) = self.tree(root).and_then(Tree::parent) else {
                break;
            };

            root = place.tree();
        }

        root
    }
}
