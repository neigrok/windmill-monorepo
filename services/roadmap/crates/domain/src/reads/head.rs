use std::collections::{BTreeMap, BTreeSet};

use crate::account::Account;
use crate::errors::AccountError;
use crate::ids::{AccountId, TreeId, TreeSeq};
use crate::plans::planned::Caller;
use crate::records::{Meta, Parent, Tree};
use crate::roadmap::Roadmap;

// What a read of a tree loads of its owner's account: the roadmaps around it, or all of them for his guides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Around {
    Tree,
    Account,
}

// A tree as the reads keyed by its id alone find it: its living scope's owner and seq, and its meta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeHead {
    tree: TreeId,
    owner: AccountId,
    seq: TreeSeq,
    meta: Option<Meta>,
}

impl TreeHead {
    pub fn new(tree: TreeId, owner: AccountId, seq: TreeSeq, meta: Option<Meta>) -> TreeHead {
        TreeHead {
            tree,
            owner,
            seq,
            meta,
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn seq(&self) -> TreeSeq {
        self.seq
    }

    // Whether the caller reads on; whether the tree stands is for the roadmaps around it to tell.
    pub fn is_readable_by(&self, caller: &Caller) -> bool {
        caller.may_read(&self.owner, self.meta.as_ref())
    }

    // A reader's guide is the tree's own, so only the owner's read reaches past the roadmaps around the tree.
    pub fn around(&self, caller: &Caller, asked: Around) -> Around {
        match asked {
            Around::Tree => Around::Tree,
            Around::Account if *caller.account() == self.owner => Around::Account,
            Around::Account => Around::Tree,
        }
    }
}

// Which way the waves around a tree go: down what each roadmap opens, then up the parents of every tree found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavePhase {
    Down,
    Up,
}

// The owner's trees around one tree as its waves find them, as C++'s `Around::tree` reads them; no tree is asked twice.
pub struct Neighbourhood {
    owner: AccountId,
    phase: WavePhase,
    asked: BTreeSet<TreeId>,
    waiting: BTreeSet<TreeId>,
    trees: BTreeMap<TreeId, Tree>,
    roadmaps: BTreeMap<TreeId, Roadmap>,
}

impl Neighbourhood {
    pub fn new(owner: AccountId, tree: TreeId) -> Neighbourhood {
        Neighbourhood {
            owner,
            phase: WavePhase::Down,
            asked: BTreeSet::new(),
            waiting: BTreeSet::from([tree]),
            trees: BTreeMap::new(),
            roadmaps: BTreeMap::new(),
        }
    }

    pub fn phase(&self) -> WavePhase {
        self.phase
    }

    // The next wave's trees, none asked before; none at all once the waves have gone down and up as far as they reach.
    pub fn waiting(&self) -> &BTreeSet<TreeId> {
        &self.waiting
    }

    // The waiting wave's tree records and the roadmaps of those present, which name the wave after it.
    pub fn with_wave(self, trees: Vec<Tree>, roadmaps: Vec<Roadmap>) -> Neighbourhood {
        let mut asked = self.asked;
        asked.extend(self.waiting);

        let mut reached = BTreeSet::new();
        match self.phase {
            WavePhase::Down => {
                for roadmap in &roadmaps {
                    reached.extend(roadmap.opened_trees());
                }
            }
            WavePhase::Up => {
                reached.extend(trees.iter().filter_map(|tree| tree.parent().map(Parent::tree)));
            }
        }

        let mut found_trees = self.trees;
        found_trees.extend(trees.into_iter().map(|tree| (tree.id(), tree)));
        let mut found_roadmaps = self.roadmaps;
        found_roadmaps.extend(roadmaps.into_iter().map(|roadmap| (roadmap.tree(), roadmap)));

        let waiting: BTreeSet<TreeId> = reached.difference(&asked).copied().collect();
        match self.phase {
            WavePhase::Down if waiting.is_empty() => {
                let parents =
                    found_trees.values().filter_map(|tree| tree.parent().map(Parent::tree));
                let waiting = parents.filter(|parent| !asked.contains(parent)).collect();
                Neighbourhood {
                    owner: self.owner,
                    phase: WavePhase::Up,
                    asked,
                    waiting,
                    trees: found_trees,
                    roadmaps: found_roadmaps,
                }
            }
            WavePhase::Down | WavePhase::Up => Neighbourhood {
                owner: self.owner,
                phase: self.phase,
                asked,
                waiting,
                trees: found_trees,
                roadmaps: found_roadmaps,
            },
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
    use crate::plans::planned::Grant;
    use crate::records::{Branch, Pointer, Step, Visibility};
    use crate::time::RecordStamp;

    use super::*;

    // Ann's tree, of the reach given, or bare where none is.
    fn head(reach: Option<Visibility>) -> TreeHead {
        let meta = reach.map(|reach| Meta::new("Big plan".to_owned()).with_reach(reach));
        let tree = TreeId::new("t_0000000000000001").unwrap();

        TreeHead::new(tree, AccountId::new("A"), TreeSeq::new(4), meta)
    }

    #[test]
    fn a_roadmap_is_its_owners_to_read_and_anyones_once_public() {
        let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);
        let bob = Caller::new(AccountId::new("B"), &[Grant::Read]);

        let private = head(Some(Visibility::Private));
        let public = head(Some(Visibility::Public));
        let bare = head(None);

        assert_eq!(
            [
                private.is_readable_by(&ann),
                private.is_readable_by(&bob),
                public.is_readable_by(&bob),
                bare.is_readable_by(&ann),
                bare.is_readable_by(&bob),
            ],
            [true, false, true, true, false]
        );
    }

    #[test]
    fn only_the_owner_reads_his_whole_account_for_guides() {
        let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);
        let bob = Caller::new(AccountId::new("B"), &[Grant::Read]);
        let public = head(Some(Visibility::Public));

        assert_eq!(
            [
                public.around(&ann, Around::Account),
                public.around(&bob, Around::Account),
                public.around(&ann, Around::Tree),
            ],
            [Around::Account, Around::Tree, Around::Tree]
        );
    }

    // Ann's tree record, under `parent` where it has one.
    fn tree(id: u64, parent: Option<u64>) -> Tree {
        let owner = StepId::new("Owner").unwrap();
        let parent = parent.map(|parent| Parent::new(TreeId::derived(parent), owner));

        Tree::new(TreeId::derived(id), parent)
    }

    // Ann's roadmap of the tree, a step branching into each of `branches` and one pointing at each of `pointed`.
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
        Roadmap::new(tree, None, steps, vec![], vec![], vec![], pointers).unwrap()
    }

    // Where the waves stand: their phase and the trees the next one asks for.
    fn standing(neighbourhood: &Neighbourhood) -> String {
        let waiting: Vec<String> = neighbourhood.waiting().iter().map(|tree| tree.text()).collect();

        format!("{:?} {}", neighbourhood.phase(), waiting.join(" "))
    }

    #[test]
    fn a_pointer_back_to_the_root_ends_the_waves_down_with_each_tree_asked_once() {
        let ann = AccountId::new("A");
        let mut stands = Vec::new();

        let from_root = Neighbourhood::new(ann.clone(), TreeId::derived(1));
        let root_found = from_root.with_wave(vec![tree(1, None)], vec![roadmap(1, &[2], &[])]);
        stands.push(standing(&root_found));
        let below_found = root_found.with_wave(vec![tree(2, Some(1))], vec![roadmap(2, &[], &[1])]);
        stands.push(standing(&below_found));

        let from_below = Neighbourhood::new(ann, TreeId::derived(2));
        let pointer_followed =
            from_below.with_wave(vec![tree(2, Some(1))], vec![roadmap(2, &[], &[1])]);
        stands.push(standing(&pointer_followed));
        let root_reached =
            pointer_followed.with_wave(vec![tree(1, None)], vec![roadmap(1, &[2], &[])]);
        stands.push(standing(&root_reached));

        assert_eq!(
            stands,
            [
                "Down t_0000000000000002",
                "Up ",
                "Down t_0000000000000001",
                "Up ",
            ]
        );
    }

    #[test]
    fn a_loop_of_parents_ends_the_waves_up_with_each_tree_asked_once() {
        let mut stands = Vec::new();

        let from_tree = Neighbourhood::new(AccountId::new("A"), TreeId::derived(3));
        let tree_found = from_tree.with_wave(vec![tree(3, Some(4))], vec![roadmap(3, &[], &[])]);
        stands.push(standing(&tree_found));
        let parent_found = tree_found.with_wave(vec![tree(4, Some(3))], vec![roadmap(4, &[], &[])]);
        stands.push(standing(&parent_found));

        let account = parent_found.into_account().unwrap();
        let held: Vec<String> = account.trees().iter().map(|tree| tree.id().text()).collect();
        assert_eq!(stands, ["Up t_0000000000000004", "Up "]);
        assert_eq!(held, ["t_0000000000000003", "t_0000000000000004"]);
    }
}
