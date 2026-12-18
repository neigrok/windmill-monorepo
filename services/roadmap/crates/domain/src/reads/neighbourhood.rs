use std::collections::{BTreeMap, BTreeSet};

use crate::account::Account;
use crate::branches::Branches;
use crate::errors::AccountError;
use crate::ids::{AccountId, TreeId};
use crate::records::{Life, Tree};
use crate::roadmap::Roadmap;

// How far around its tree a neighbourhood reaches: what a read of it shows, or that and each root its counts reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Tree,
    CountingRoots,
}

// Which tree records a wave reads: every one the owner keeps, or those of some trees by key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Records {
    Every,
    Of(BTreeSet<TreeId>),
}

// What a neighbourhood reads next: tree records, the roadmaps of present trees, their openers by ref, or nothing more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wave {
    Records(Records),
    Roadmaps(BTreeSet<TreeId>),
    OpenersOf(BTreeSet<TreeId>),
    Done,
}

// The owner's trees around one tree as its waves find them, each record, roadmap and opener asked once.
pub struct Neighbourhood {
    owner: AccountId,
    tree: TreeId,
    reach: Reach,
    records_asked: Records,
    roadmaps_asked: BTreeSet<TreeId>,
    openers_asked: BTreeSet<TreeId>,
    trees: BTreeMap<TreeId, Tree>,
    roadmaps: BTreeMap<TreeId, Roadmap>,
    openers: BTreeSet<TreeId>,
}

impl Neighbourhood {
    pub fn new(owner: AccountId, tree: TreeId, reach: Reach) -> Neighbourhood {
        Neighbourhood {
            owner,
            tree,
            reach,
            records_asked: Records::Of(BTreeSet::new()),
            roadmaps_asked: BTreeSet::new(),
            openers_asked: BTreeSet::new(),
            trees: BTreeMap::new(),
            roadmaps: BTreeMap::new(),
            openers: BTreeSet::new(),
        }
    }

    // The tree, what it opens in turn and every tree above; counting roots, each root its counts may reach as well.
    pub fn wave(&self) -> Wave {
        if self.reach == Reach::CountingRoots && self.records_asked != Records::Every {
            return Wave::Records(Records::Every);
        }

        let branches = Branches::new(self.trees.values().collect());

        let mut wanted = BTreeSet::from([self.tree]);
        let mut opening = vec![self.tree];
        while let Some(tree) = opening.pop() {
            let opened = self.roadmaps.get(&tree).map(Roadmap::opened_trees).unwrap_or_default();
            for next in opened {
                if wanted.insert(next) {
                    opening.push(next);
                }
            }
        }

        let mut held = BTreeSet::new();
        match self.reach {
            Reach::Tree => {}
            Reach::CountingRoots => {
                let mut roots = BTreeSet::from([self.tree, branches.root(self.tree)]);
                roots.extend(self.openers.iter().map(|&opener| branches.root(opener)));
                for root in roots {
                    held.insert(root);
                    held.extend(branches.under(root));
                }

                wanted.extend(&held);
            }
        }

        let mut above: Vec<TreeId> = wanted.iter().copied().collect();
        while let Some(tree) = above.pop() {
            let Some(parent) = self.trees.get(&tree).and_then(Tree::parent) else {
                continue;
            };
            if wanted.insert(parent.tree()) {
                above.push(parent.tree());
            }
        }

        let unrecorded: BTreeSet<TreeId> = match &self.records_asked {
            Records::Every => BTreeSet::new(),
            Records::Of(asked) => wanted.difference(asked).copied().collect(),
        };
        if !unrecorded.is_empty() {
            return Wave::Records(Records::Of(unrecorded));
        }

        let unread: BTreeSet<TreeId> = wanted
            .into_iter()
            .filter(|tree| self.trees.get(tree).is_some_and(Life::present))
            .filter(|tree| !self.roadmaps_asked.contains(tree))
            .collect();
        if !unread.is_empty() {
            return Wave::Roadmaps(unread);
        }

        let unsearched: BTreeSet<TreeId> = held.difference(&self.openers_asked).copied().collect();
        if !unsearched.is_empty() {
            return Wave::OpenersOf(unsearched);
        }

        Wave::Done
    }

    // The records a wave asked for; an asked tree the store holds no record of stays asked.
    pub fn with_records(self, asked: &Records, trees: Vec<Tree>) -> Neighbourhood {
        let records_asked = match (self.records_asked, asked) {
            (Records::Of(held), Records::Of(asked)) => Records::Of(&held | asked),
            (Records::Of(_), Records::Every)
            | (Records::Every, Records::Every | Records::Of(_)) => Records::Every,
        };

        let mut found_trees = self.trees;
        found_trees.extend(trees.into_iter().map(|tree| (tree.id(), tree)));

        Neighbourhood {
            records_asked,
            trees: found_trees,
            ..self
        }
    }

    // The roadmaps of the present trees a wave asked for.
    pub fn with_roadmaps(self, asked: &BTreeSet<TreeId>, roadmaps: Vec<Roadmap>) -> Neighbourhood {
        let roadmaps_asked = &self.roadmaps_asked | asked;

        let mut found_roadmaps = self.roadmaps;
        found_roadmaps.extend(roadmaps.into_iter().map(|roadmap| (roadmap.tree(), roadmap)));

        Neighbourhood {
            roadmaps_asked,
            roadmaps: found_roadmaps,
            ..self
        }
    }

    // The trees whose overlays keep a pointer opening one of the searched trees.
    pub fn with_openers(self, searched: &BTreeSet<TreeId>, openers: Vec<TreeId>) -> Neighbourhood {
        let openers_asked = &self.openers_asked | searched;

        let mut found_openers = self.openers;
        found_openers.extend(openers);

        Neighbourhood {
            openers_asked,
            openers: found_openers,
            ..self
        }
    }

    pub fn into_account(self) -> Result<Account, AccountError> {
        let trees = self.trees.into_values().collect();
        let roadmaps = self.roadmaps.into_values().collect();

        Account::new(self.owner, trees, roadmaps)
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::StepId;
    use crate::records::{Branch, Meta, Parent, Pointer, Step};
    use crate::time::RecordStamp;

    use super::*;

    // Ann's tree record, seated at the first branching step of `parent` where it has one.
    fn tree(id: u64, parent: Option<u64>) -> Tree {
        let seat = StepId::derived("Branch", 0);
        let parent = parent.map(|parent| Parent::new(TreeId::derived(parent), seat));

        Tree::new(TreeId::derived(id), parent)
    }

    // Ann's titled roadmap of the tree, a step branching into each of `branches` and one pointing at each of `pointed`.
    fn roadmap(id: u64, branches: &[u64], pointed: &[u64]) -> Roadmap {
        let mut steps = Vec::new();
        for (ordinal, opens) in branches.iter().enumerate() {
            let branch = Branch::new(TreeId::derived(*opens), RecordStamp::Unstamped);
            let step = Step::new(StepId::derived("Branch", ordinal), RecordStamp::Unstamped);
            steps.push(step.with_branch(Some(branch)));
        }

        let mut pointers = Vec::new();
        for (ordinal, opens) in pointed.iter().enumerate() {
            let step = StepId::derived("Pointer", ordinal);
            steps.push(Step::new(step.clone(), RecordStamp::Unstamped));
            pointers.push(Pointer::new(
                step,
                TreeId::derived(*opens),
                RecordStamp::Unstamped,
            ));
        }

        let tree = TreeId::derived(id);
        let meta = Some(Meta::new("Big plan".to_owned()));
        Roadmap::new(tree, meta, steps, vec![], vec![], vec![], pointers).unwrap()
    }

    // Each wave the neighbourhood asks until it is done, as lines, each answered from Ann's planted trees and roadmaps.
    fn waves(
        from: Neighbourhood,
        trees: &[Tree],
        roadmaps: &BTreeMap<u64, (Vec<u64>, Vec<u64>)>,
    ) -> (Vec<String>, Account) {
        let digits = |asked: &BTreeSet<TreeId>| -> String {
            let texts: Vec<String> =
                asked.iter().map(|tree| tree.text()[17..].to_owned()).collect();
            texts.join(" ")
        };
        let planted = |id: &u64| TreeId::derived(*id);

        let mut lines = Vec::new();
        let mut neighbourhood = from;
        loop {
            neighbourhood = match neighbourhood.wave() {
                Wave::Records(Records::Every) => {
                    lines.push("Records every".to_owned());
                    neighbourhood.with_records(&Records::Every, trees.to_vec())
                }
                Wave::Records(Records::Of(asked)) => {
                    lines.push(format!("Records of {}", digits(&asked)));
                    let found = trees.iter().filter(|tree| asked.contains(&tree.id())).cloned();
                    neighbourhood.with_records(&Records::Of(asked.clone()), found.collect())
                }
                Wave::Roadmaps(asked) => {
                    lines.push(format!("Roadmaps {}", digits(&asked)));
                    let found = roadmaps
                        .iter()
                        .filter(|(id, _)| asked.contains(&planted(id)))
                        .map(|(id, (branches, pointed))| roadmap(*id, branches, pointed));
                    neighbourhood.with_roadmaps(&asked, found.collect())
                }
                Wave::OpenersOf(searched) => {
                    lines.push(format!("OpenersOf {}", digits(&searched)));
                    let openers = roadmaps
                        .iter()
                        .filter(|(_, (_, pointed))| {
                            pointed.iter().any(|id| searched.contains(&planted(id)))
                        })
                        .map(|(id, _)| planted(id));
                    neighbourhood.with_openers(&searched, openers.collect())
                }
                Wave::Done => break,
            };
        }

        (lines, neighbourhood.into_account().unwrap())
    }

    #[test]
    fn a_read_of_a_tree_asks_the_records_up_its_parents_then_their_roadmaps_then_what_they_open() {
        let trees = [
            tree(1, None),
            tree(2, Some(1)),
            tree(3, None),
            tree(4, None),
        ];
        let roadmaps = BTreeMap::from([
            (1, (vec![2], vec![4])),
            (2, (vec![], vec![3])),
            (3, (vec![], vec![])),
            (4, (vec![], vec![])),
        ]);

        let from_tree = Neighbourhood::new(AccountId::new("A"), TreeId::derived(2), Reach::Tree);
        let (lines, account) = waves(from_tree, &trees, &roadmaps);

        let read: Vec<String> =
            account.roadmaps().iter().map(|roadmap| roadmap.tree().text()).collect();
        assert_eq!(
            lines,
            [
                "Records of 2",
                "Records of 1",
                "Roadmaps 1 2",
                "Records of 3",
                "Roadmaps 3"
            ]
        );
        assert_eq!(
            read,
            [
                "t_0000000000000001",
                "t_0000000000000002",
                "t_0000000000000003"
            ]
        );
    }

    #[test]
    fn a_loop_of_parents_or_a_pointer_back_to_the_root_ends_the_waves_with_each_tree_asked_once() {
        let looped = [tree(3, Some(4)), tree(4, Some(3))];
        let looped_roadmaps = BTreeMap::from([(3, (vec![], vec![])), (4, (vec![], vec![]))]);
        let pointed_back = [tree(1, None), tree(2, Some(1))];
        let pointed_back_roadmaps =
            BTreeMap::from([(1, (vec![2], vec![])), (2, (vec![], vec![1]))]);

        let in_loop = Neighbourhood::new(AccountId::new("A"), TreeId::derived(3), Reach::Tree);
        let (loop_lines, _) = waves(in_loop, &looped, &looped_roadmaps);
        let below_root = Neighbourhood::new(AccountId::new("A"), TreeId::derived(2), Reach::Tree);
        let (pointer_lines, _) = waves(below_root, &pointed_back, &pointed_back_roadmaps);

        assert_eq!(loop_lines, ["Records of 3", "Records of 4", "Roadmaps 3 4"]);
        assert_eq!(
            pointer_lines,
            ["Records of 2", "Records of 1", "Roadmaps 1 2"]
        );
    }

    #[test]
    fn counting_roots_reads_every_record_then_the_trees_under_each_root_by_parent_and_their_openers()
     {
        let trees = [
            tree(1, None),
            tree(2, Some(1)),
            tree(3, None),
            tree(4, None),
            tree(6, Some(3)),
        ];
        let roadmaps = BTreeMap::from([
            (1, (vec![2], vec![])),
            (2, (vec![], vec![])),
            (3, (vec![], vec![2])),
            (4, (vec![], vec![])),
            (6, (vec![], vec![])),
        ]);

        let from_tree = Neighbourhood::new(
            AccountId::new("A"),
            TreeId::derived(2),
            Reach::CountingRoots,
        );
        let (lines, account) = waves(from_tree, &trees, &roadmaps);

        let roots = account.roots_counting(TreeId::derived(2));
        let roots: Vec<String> = roots.iter().map(|tree| tree.text()).collect();
        assert_eq!(
            lines,
            [
                "Records every",
                "Roadmaps 1 2",
                "OpenersOf 1 2",
                "Roadmaps 3 6",
                "OpenersOf 3 6",
            ]
        );
        assert_eq!(roots, ["t_0000000000000001", "t_0000000000000003"]);
    }
}
