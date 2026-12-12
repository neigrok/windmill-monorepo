use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::ids::TreeId;
use crate::records::{Life, Parent, Tree};

pub struct Branches<'a> {
    trees: BTreeMap<TreeId, &'a Tree>,
    alive_children: BTreeMap<TreeId, Vec<TreeId>>,
    alive_owned: BTreeMap<&'a Parent, Vec<TreeId>>,
}

impl<'a> Branches<'a> {
    pub const MAX_DEPTH: usize = 8;

    pub fn new(trees: &'a [Tree]) -> Branches<'a> {
        let trees_by_id: BTreeMap<TreeId, &'a Tree> =
            trees.iter().map(|tree| (tree.id(), tree)).collect();

        let mut alive_children: BTreeMap<TreeId, Vec<TreeId>> = BTreeMap::new();
        let mut alive_owned: BTreeMap<&'a Parent, Vec<TreeId>> = BTreeMap::new();
        for &tree in trees_by_id.values().filter(|tree| tree.present()) {
            if let Some(place) = tree.parent() {
                alive_children.entry(place.tree()).or_default().push(tree.id());
                alive_owned.entry(place).or_default().push(tree.id());
            }
        }

        Branches {
            trees: trees_by_id,
            alive_children,
            alive_owned,
        }
    }

    pub fn tree(&self, id: TreeId) -> Option<&'a Tree> {
        self.trees.get(&id).copied()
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
