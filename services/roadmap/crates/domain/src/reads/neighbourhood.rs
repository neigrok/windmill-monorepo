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
    opening: BTreeSet<TreeId>,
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
            opening: BTreeSet::new(),
            reach,
            records_asked: Records::Of(BTreeSet::new()),
            roadmaps_asked: BTreeSet::new(),
            openers_asked: BTreeSet::new(),
            trees: BTreeMap::new(),
            roadmaps: BTreeMap::new(),
            openers: BTreeSet::new(),
        }
    }

    // The same neighbourhood around the trees an edit of its tree would open as well, read as the tree is.
    pub fn with_opening(self, opening: &BTreeSet<TreeId>) -> Neighbourhood {
        Neighbourhood {
            opening: opening.clone(),
            ..self
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    // The tree, what it opens in turn and every tree above; counting roots, each root its counts may reach as well.
    pub fn wave(&self) -> Wave {
        if self.reach == Reach::CountingRoots && self.records_asked != Records::Every {
            return Wave::Records(Records::Every);
        }

        let branches = Branches::new(self.trees.values().collect());

        let mut wanted = &BTreeSet::from([self.tree]) | &self.opening;
        let mut opening: Vec<TreeId> = wanted.iter().copied().collect();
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

    // Ann's titled roadmap as planted: steps branching into `branches` and steps pointing at `pointed`.
    struct PlantedRoadmap {
        tree: u64,
        branches: Vec<u64>,
        pointed: Vec<u64>,
    }

    impl PlantedRoadmap {
        fn new(tree: u64, branches: &[u64], pointed: &[u64]) -> PlantedRoadmap {
            PlantedRoadmap {
                tree,
                branches: branches.to_vec(),
                pointed: pointed.to_vec(),
            }
        }

        fn roadmap(&self) -> Roadmap {
            let mut steps = Vec::new();
            for (ordinal, opens) in self.branches.iter().enumerate() {
                let branch = Branch::new(TreeId::derived(*opens), RecordStamp::Unstamped);
                let step = Step::new(StepId::derived("Branch", ordinal), RecordStamp::Unstamped);
                steps.push(step.with_branch(Some(branch)));
            }

            let mut pointers = Vec::new();
            for (ordinal, opens) in self.pointed.iter().enumerate() {
                let step = StepId::derived("Pointer", ordinal);
                steps.push(Step::new(step.clone(), RecordStamp::Unstamped));
                pointers.push(Pointer::new(
                    step,
                    TreeId::derived(*opens),
                    RecordStamp::Unstamped,
                ));
            }

            let tree = TreeId::derived(self.tree);
            let meta = Some(Meta::new("Big plan".to_owned()));
            Roadmap::new(tree, meta, steps, vec![], vec![], vec![], pointers).unwrap()
        }
    }

    // Each wave a neighbourhood asked, a line naming planted trees by number, and the account the waves gathered.
    struct Waves {
        lines: Vec<String>,
        account: Account,
    }

    // The waves the neighbourhood asks until it is done, each answered from Ann's planted trees and roadmaps.
    fn waves(from: Neighbourhood, trees: &[Tree], roadmaps: &[PlantedRoadmap]) -> Waves {
        let numbers = |asked: &BTreeSet<TreeId>| -> String {
            let numbers: Vec<String> = asked
                .iter()
                .map(|tree| {
                    let text = tree.text();
                    let digits = text.strip_prefix("t_").unwrap();
                    u64::from_str_radix(digits, 16).unwrap().to_string()
                })
                .collect();
            numbers.join(" ")
        };
        let planted = |planted: &PlantedRoadmap| TreeId::derived(planted.tree);

        let mut lines = Vec::new();
        let mut neighbourhood = from;
        loop {
            neighbourhood = match neighbourhood.wave() {
                Wave::Records(Records::Every) => {
                    lines.push("Records every".to_owned());
                    neighbourhood.with_records(&Records::Every, trees.to_vec())
                }
                Wave::Records(Records::Of(asked)) => {
                    lines.push(format!("Records of {}", numbers(&asked)));
                    let found = trees.iter().filter(|tree| asked.contains(&tree.id())).cloned();
                    neighbourhood.with_records(&Records::Of(asked.clone()), found.collect())
                }
                Wave::Roadmaps(asked) => {
                    lines.push(format!("Roadmaps {}", numbers(&asked)));
                    let found = roadmaps
                        .iter()
                        .filter(|roadmap| asked.contains(&planted(roadmap)))
                        .map(PlantedRoadmap::roadmap);
                    neighbourhood.with_roadmaps(&asked, found.collect())
                }
                Wave::OpenersOf(searched) => {
                    lines.push(format!("OpenersOf {}", numbers(&searched)));
                    let openers = roadmaps
                        .iter()
                        .filter(|roadmap| {
                            roadmap
                                .pointed
                                .iter()
                                .any(|id| searched.contains(&TreeId::derived(*id)))
                        })
                        .map(planted);
                    neighbourhood.with_openers(&searched, openers.collect())
                }
                Wave::Done => break,
            };
        }

        Waves {
            lines,
            account: neighbourhood.into_account().unwrap(),
        }
    }

    #[test]
    fn a_read_of_a_tree_asks_the_records_up_its_parents_then_their_roadmaps_then_what_they_open() {
        let trees = [
            tree(1, None),
            tree(2, Some(1)),
            tree(3, None),
            tree(4, None),
        ];
        let roadmaps = [
            PlantedRoadmap::new(1, &[2], &[4]),
            PlantedRoadmap::new(2, &[], &[3]),
            PlantedRoadmap::new(3, &[], &[]),
            PlantedRoadmap::new(4, &[], &[]),
        ];

        let from_tree = Neighbourhood::new(AccountId::new("A"), TreeId::derived(2), Reach::Tree);
        let waves = waves(from_tree, &trees, &roadmaps);

        let read: Vec<String> =
            waves.account.roadmaps().iter().map(|roadmap| roadmap.tree().text()).collect();
        assert_eq!(
            waves.lines,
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
    fn an_edits_neighbourhood_reads_the_trees_it_would_open_as_it_reads_its_own() {
        let trees = [
            tree(1, None),
            tree(2, Some(1)),
            tree(3, Some(5)),
            tree(4, None),
            tree(5, None),
        ];
        let roadmaps = [
            PlantedRoadmap::new(1, &[2], &[]),
            PlantedRoadmap::new(2, &[], &[]),
            PlantedRoadmap::new(3, &[], &[4]),
            PlantedRoadmap::new(4, &[], &[]),
            PlantedRoadmap::new(5, &[3], &[]),
        ];

        let opening = BTreeSet::from([TreeId::derived(3)]);
        let from_tree = Neighbourhood::new(AccountId::new("A"), TreeId::derived(2), Reach::Tree);
        let waves = waves(from_tree.with_opening(&opening), &trees, &roadmaps);

        let read: Vec<String> =
            waves.account.roadmaps().iter().map(|roadmap| roadmap.tree().text()).collect();
        assert_eq!(
            waves.lines,
            [
                "Records of 2 3",
                "Records of 1 5",
                "Roadmaps 1 2 3 5",
                "Records of 4",
                "Roadmaps 4"
            ]
        );
        assert_eq!(
            read,
            [
                "t_0000000000000001",
                "t_0000000000000002",
                "t_0000000000000003",
                "t_0000000000000004",
                "t_0000000000000005"
            ]
        );
    }

    #[test]
    fn a_loop_of_parents_or_a_pointer_back_to_the_root_ends_the_waves_with_each_tree_asked_once() {
        let looped = [tree(3, Some(4)), tree(4, Some(3))];
        let looped_roadmaps = [
            PlantedRoadmap::new(3, &[], &[]),
            PlantedRoadmap::new(4, &[], &[]),
        ];
        let pointed_back = [tree(1, None), tree(2, Some(1))];
        let pointed_back_roadmaps = [
            PlantedRoadmap::new(1, &[2], &[]),
            PlantedRoadmap::new(2, &[], &[1]),
        ];

        let in_loop = Neighbourhood::new(AccountId::new("A"), TreeId::derived(3), Reach::Tree);
        let in_loop_waves = waves(in_loop, &looped, &looped_roadmaps);
        let below_root = Neighbourhood::new(AccountId::new("A"), TreeId::derived(2), Reach::Tree);
        let below_root_waves = waves(below_root, &pointed_back, &pointed_back_roadmaps);

        assert_eq!(
            in_loop_waves.lines,
            ["Records of 3", "Records of 4", "Roadmaps 3 4"]
        );
        assert_eq!(
            below_root_waves.lines,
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
        let roadmaps = [
            PlantedRoadmap::new(1, &[2], &[]),
            PlantedRoadmap::new(2, &[], &[]),
            PlantedRoadmap::new(3, &[], &[2]),
            PlantedRoadmap::new(4, &[], &[]),
            PlantedRoadmap::new(6, &[], &[]),
        ];

        let from_tree = Neighbourhood::new(
            AccountId::new("A"),
            TreeId::derived(2),
            Reach::CountingRoots,
        );
        let waves = waves(from_tree, &trees, &roadmaps);

        let roots = waves.account.roots_counting(TreeId::derived(2));
        let roots: Vec<String> = roots.iter().map(|tree| tree.text()).collect();
        assert_eq!(
            waves.lines,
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
