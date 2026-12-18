use std::collections::BTreeMap;

use crate::account::{Account, Counts, Opening, OpeningKind, OpeningStatus};
use crate::ids::{StepId, TreeId, TreeSeq};
use crate::plans::planned::Caller;
use crate::reads::graph::FollowGraph;
use crate::reads::guides::{Guide, GuideSource, Guides};
use crate::records::{Life, Mark, MarkStatus, Parent, Step};
use crate::roadmap::Roadmap;

// One roadmap as its caller reads it: the owner's account, for what openings come to, and the caller's own marks.
pub struct TreeRead {
    account: Account,
    tree: TreeId,
    seq: TreeSeq,
    owned: bool,
    own_marks: BTreeMap<StepId, Mark>,
}

impl TreeRead {
    // None where the roadmap does not stand or is closed to the caller now: to him there is no such tree.
    pub fn new(account: Account, caller: &Caller, tree: TreeId, seq: TreeSeq) -> Option<TreeRead> {
        caller.readable_roadmap(&account, tree).ok()?;

        let owned = caller.account() == account.owner();
        Some(TreeRead {
            account,
            tree,
            seq,
            owned,
            own_marks: BTreeMap::new(),
        })
    }

    // The caller's own marks, taken only once the tree is found readable, so a closed tree's overlay shows nothing.
    pub fn with_own_marks(self, own_marks: Vec<Mark>) -> TreeRead {
        TreeRead {
            own_marks: own_marks.into_iter().map(|mark| (mark.step().clone(), mark)).collect(),
            ..self
        }
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn seq(&self) -> TreeSeq {
        self.seq
    }

    pub fn roadmap(&self) -> &Roadmap {
        match self.account.roadmap(self.tree) {
            Some(roadmap) => roadmap,
            None => unreachable!("a tree is read only once its roadmap is found readable"),
        }
    }

    pub fn is_owned(&self) -> bool {
        self.owned
    }

    // A subtree's name is its owning step's label.
    pub fn title(&self) -> &str {
        self.account.title(self.tree).unwrap_or("")
    }

    pub fn path(&self) -> Vec<&Parent> {
        self.account.path(self.tree)
    }

    pub fn root(&self) -> TreeId {
        self.path().first().map_or(self.tree, |parent| parent.tree())
    }

    pub fn mark(&self, step: &StepId) -> Option<&Mark> {
        self.own_marks.get(step)
    }

    // The opening a step follows, to this caller: a subtree to anyone, a pointer to the owner alone, since it is his.
    pub fn opening(&self, step: &StepId) -> Option<&Opening> {
        let opening = self.account.followed_opening(self.tree, step)?;

        match opening.kind() {
            OpeningKind::Subtree => Some(opening),
            OpeningKind::Pointer => self.owned.then_some(opening),
        }
    }

    // What a step opens, to the owner alone: the opened tree may be private, and its title is his words.
    pub fn opens(&self, step: &StepId) -> Option<OpenedTree<'_>> {
        if !self.owned {
            return None;
        }

        let opening = self.opening(step)?;
        match opening.status() {
            OpeningStatus::Loaded => Some(OpenedTree::new(&self.account, opening.tree())),
            OpeningStatus::Unread | OpeningStatus::Unknown | OpeningStatus::Dangling => None,
        }
    }

    // The subtree a step owns, to anyone who reads the roadmap.
    pub fn subtree(&self, step: &StepId) -> Option<OpenedTree<'_>> {
        let opening = self.opening(step)?;

        match opening.kind() {
            OpeningKind::Subtree => Some(OpenedTree::new(&self.account, opening.tree())),
            OpeningKind::Pointer => None,
        }
    }

    // A step whose opening is followed is complete when what it opens is; any other by the caller's own mark.
    pub fn completed(&self) -> Vec<&Step> {
        self.roadmap()
            .steps()
            .iter()
            .filter(|step| step.present())
            .filter(|step| match self.opening(step.id()) {
                Some(opening) => self.account.is_complete(opening.tree()),
                None => self.mark(step.id()).is_some_and(Mark::is_complete),
            })
            .collect()
    }

    pub fn graph(&self) -> FollowGraph<'_> {
        let completed = self.completed();
        FollowGraph::new(self.roadmap(), &completed)
    }

    // The owner reads the guides above the roadmap too; anyone else its own guide alone, where it has one.
    pub fn guides(&self) -> Vec<Guide<'_>> {
        if self.is_owned() {
            return Guides::new(&self.account, self.tree).farthest_first().to_vec();
        }

        let own = self.roadmap().meta().map_or("", |meta| meta.guide());
        if own.is_empty() {
            return Vec::new();
        }
        let source = GuideSource::Roadmap(self.tree);
        vec![Guide::new(source, self.title(), own, false)]
    }

    // The caller's own guide is the one written on this roadmap, not inherited from above it.
    pub fn guide_is_own(&self) -> bool {
        let inherited = self.roadmap().meta().is_some_and(|meta| meta.guide_inherited());
        self.is_owned() && !inherited
    }

    // The caller's own marks on present steps, by status, in id order.
    pub fn marked(&self, status: MarkStatus) -> Vec<&Mark> {
        self.own_marks
            .values()
            .filter(|mark| mark.status() == status)
            .filter(|mark| self.roadmap().step(mark.step()).is_some_and(|step| step.present()))
            .collect()
    }
}

// A tree a step opens, as its reader sees it: its title, and what its owner did there where his trees were followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenedTree<'a> {
    tree: TreeId,
    title: &'a str,
    counts: Option<Counts>,
}

impl<'a> OpenedTree<'a> {
    pub fn new(account: &'a Account, tree: TreeId) -> OpenedTree<'a> {
        OpenedTree {
            tree,
            title: account.title(tree).unwrap_or(""),
            counts: account.counts(tree),
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn title(&self) -> &'a str {
        self.title
    }

    pub fn counts(&self) -> Option<Counts> {
        self.counts
    }

    pub fn is_complete(&self) -> bool {
        self.counts.is_some_and(Counts::is_complete)
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, FracKey};
    use crate::plans::planned::Grant;
    use crate::records::{Branch, Meta, Pointer, Tree, Visibility};
    use crate::time::RecordStamp;

    use super::*;

    // A test's step ids are written by hand, so one that does not parse fails the test it is written in.
    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    // The tests mark only to complete, and the stamp plays no part in a read.
    fn mark(id: &str) -> Mark {
        Mark::new(step(id), MarkStatus::Complete, RecordStamp::Unstamped)
    }

    // John Doe's public roadmap: a step done, one owning a finished subtree, one open, one pointing at a finished plan.
    fn account() -> Account {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let below = TreeId::new("t_0000000000000002").unwrap();
        let private = TreeId::new("t_0000000000000003").unwrap();

        let meta = Meta::new("Home".to_owned())
            .with_visibility(Visibility::Public)
            .with_reach(Visibility::Public);
        let steps = vec![
            Step::new(step("Big task"), RecordStamp::Unstamped).with_ord(FracKey::new("a0")),
            Step::new(step("Owner"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a1"))
                .with_label("Owner".to_owned())
                .with_branch(Some(Branch::new(below, RecordStamp::Unstamped))),
            Step::new(step("Small task"), RecordStamp::Unstamped).with_ord(FracKey::new("a2")),
            Step::new(step("Pointer"), RecordStamp::Unstamped).with_ord(FracKey::new("a3")),
        ];
        let home_roadmap = Roadmap::new(
            home,
            Some(meta),
            steps,
            vec![],
            vec![],
            vec![mark("Big task")],
            vec![Pointer::new(
                step("Pointer"),
                private,
                RecordStamp::Unstamped,
            )],
        )
        .unwrap();

        let below_meta = Meta::new(String::new()).with_reach(Visibility::Public);
        let below_steps =
            vec![Step::new(step("Leaf"), RecordStamp::Unstamped).with_ord(FracKey::new("a0"))];
        let below_roadmap = Roadmap::new(
            below,
            Some(below_meta),
            below_steps,
            vec![],
            vec![],
            vec![mark("Leaf")],
            vec![],
        )
        .unwrap();

        let private_meta = Meta::new("Secret plan".to_owned());
        let private_steps =
            vec![Step::new(step("Secret"), RecordStamp::Unstamped).with_ord(FracKey::new("a0"))];
        let private_roadmap = Roadmap::new(
            private,
            Some(private_meta),
            private_steps,
            vec![],
            vec![],
            vec![mark("Secret")],
            vec![],
        )
        .unwrap();

        let trees = vec![
            Tree::new(home, None),
            Tree::new(below, Some(Parent::new(home, step("Owner")))),
            Tree::new(private, None),
        ];
        Account::new(
            AccountId::new("john-doe"),
            trees,
            vec![home_roadmap, below_roadmap, private_roadmap],
        )
        .unwrap()
    }

    #[test]
    fn a_reader_completes_by_his_own_marks_while_a_subtree_comes_to_what_its_owner_did() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let owner = Caller::new(AccountId::new("john-doe"), &[Grant::Read]);
        let reader = Caller::new(AccountId::new("jane-roe"), &[Grant::Read]);

        let owned = TreeRead::new(account(), &owner, home, TreeSeq::new(1)).unwrap();
        let owned = owned.with_own_marks(vec![mark("Big task")]);
        let read = TreeRead::new(account(), &reader, home, TreeSeq::new(1)).unwrap();
        let read = read.with_own_marks(vec![mark("Small task")]);

        let completed = |read: &TreeRead| -> Vec<String> {
            read.completed().iter().map(|step| step.id().as_str().to_owned()).collect()
        };
        assert_eq!(completed(&owned), ["Big task", "Owner", "Pointer"]);
        assert_eq!(completed(&read), ["Owner", "Small task"]);
        assert_eq!((owned.is_owned(), read.is_owned()), (true, false));
    }

    #[test]
    fn the_owner_alone_reads_what_a_step_opens_while_anyone_reads_the_subtree_it_owns() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let below = TreeId::new("t_0000000000000002").unwrap();
        let owner = Caller::new(AccountId::new("john-doe"), &[Grant::Read]);
        let reader = Caller::new(AccountId::new("jane-roe"), &[Grant::Read]);

        let owned = TreeRead::new(account(), &owner, home, TreeSeq::new(1)).unwrap();
        let read = TreeRead::new(account(), &reader, home, TreeSeq::new(1)).unwrap();

        let finished = Some(Counts::new(1, 1));
        let opened = Some(OpenedTree {
            tree: below,
            title: "Owner",
            counts: finished,
        });
        assert_eq!(owned.opens(&step("Owner")), opened);
        assert_eq!(owned.subtree(&step("Owner")), opened);
        assert_eq!(read.opens(&step("Owner")), None);
        assert_eq!(read.subtree(&step("Owner")), opened);
        assert_eq!(owned.opens(&step("Big task")), None);

        let pointed = Some(OpenedTree {
            tree: TreeId::new("t_0000000000000003").unwrap(),
            title: "Secret plan",
            counts: finished,
        });
        assert_eq!(owned.opens(&step("Pointer")), pointed);
        assert_eq!(owned.subtree(&step("Pointer")), None);
        assert_eq!(read.opens(&step("Pointer")), None);
        assert_eq!(read.subtree(&step("Pointer")), None);
    }

    #[test]
    fn a_roadmap_closed_to_its_reader_is_no_such_tree_whatever_marks_he_would_bring() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let owner = Caller::new(AccountId::new("john-doe"), &[Grant::Read]);
        let reader = Caller::new(AccountId::new("jane-roe"), &[Grant::Read]);

        let closed = || {
            let private_meta = Meta::new("Home".to_owned());
            let steps = vec![Step::new(step("Big task"), RecordStamp::Unstamped)];
            let roadmap = Roadmap::new(
                home,
                Some(private_meta),
                steps,
                vec![],
                vec![],
                vec![],
                vec![],
            )
            .unwrap();
            Account::new(
                AccountId::new("john-doe"),
                vec![Tree::new(home, None)],
                vec![roadmap],
            )
            .unwrap()
        };

        let completed = |caller: &Caller| -> Option<Vec<String>> {
            let read = TreeRead::new(closed(), caller, home, TreeSeq::new(1))?;
            let read = read.with_own_marks(vec![mark("Big task")]);
            Some(read.completed().iter().map(|step| step.id().as_str().to_owned()).collect())
        };
        assert_eq!(completed(&reader), None);
        assert_eq!(completed(&owner), Some(vec!["Big task".to_owned()]));
    }

    #[test]
    fn a_tree_the_account_does_not_hold_is_no_such_tree() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let absent = TreeId::new("t_00000000000000ff").unwrap();
        let reader = Caller::new(AccountId::new("jane-roe"), &[Grant::Read]);

        let refused =
            TreeRead::new(account(), &reader, absent, TreeSeq::new(1)).map(|read| read.tree());
        let read = TreeRead::new(account(), &reader, home, TreeSeq::new(1)).map(|read| read.tree());

        assert_eq!(refused, None);
        assert_eq!(read, Some(home));
    }
}
