use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use crate::branches::Branches;
use crate::errors::AccountError;
use crate::folders::{Folder, Folders};
use crate::ids::{AccountId, StepId, TreeId};
use crate::intent::Writes;
use crate::reachability::Components;
use crate::records::{Branch, Life, Mark, Meta, Parent, Step, Tree};
use crate::roadmap::Roadmap;
use crate::time::DatedStamp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Stands { root: TreeId, depth: usize },
    Hidden,
    Unknown,
}

impl Standing {
    pub fn stands(self) -> bool {
        match self {
            Standing::Stands { .. } => true,
            Standing::Hidden | Standing::Unknown => false,
        }
    }

    fn own(tree: &Tree, roadmap: Option<&Roadmap>) -> Option<Standing> {
        if !tree.present() {
            return Some(Standing::Hidden);
        }
        if tree.parent().is_some() {
            return None;
        }
        if roadmap.is_some_and(|roadmap| roadmap.meta().is_none()) {
            return Some(Standing::Hidden);
        }

        Some(Standing::Stands {
            root: tree.id(),
            depth: 0,
        })
    }

    fn below(self, holder: Option<&Roadmap>, step: &StepId) -> Standing {
        match (self, holder) {
            (Standing::Stands { root, depth }, Some(holder))
                if holder.step(step).is_some_and(Step::present) =>
            {
                Standing::Stands {
                    root,
                    depth: depth + 1,
                }
            }
            (Standing::Stands { .. }, Some(_)) => Standing::Hidden,
            (Standing::Stands { .. }, None) => Standing::Unknown,
            (Standing::Hidden, _) => Standing::Hidden,
            (Standing::Unknown, _) => Standing::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningKind {
    Subtree,
    Pointer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningStatus {
    Loaded,
    Unread,
    Unknown,
    Dangling,
}

impl OpeningStatus {
    pub fn new(target: Standing, target_read: bool) -> OpeningStatus {
        match target {
            Standing::Stands { .. } if target_read => OpeningStatus::Loaded,
            Standing::Stands { .. } => OpeningStatus::Unread,
            Standing::Hidden => OpeningStatus::Dangling,
            Standing::Unknown => OpeningStatus::Unknown,
        }
    }

    pub fn standing() -> [OpeningStatus; 2] {
        [OpeningStatus::Loaded, OpeningStatus::Unread]
    }

    pub fn followed() -> [OpeningStatus; 3] {
        [
            OpeningStatus::Loaded,
            OpeningStatus::Unread,
            OpeningStatus::Unknown,
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    step: StepId,
    kind: OpeningKind,
    tree: TreeId,
    status: OpeningStatus,
}

impl Opening {
    pub fn new(step: StepId, kind: OpeningKind, tree: TreeId, status: OpeningStatus) -> Opening {
        Opening {
            step,
            kind,
            tree,
            status,
        }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn kind(&self) -> OpeningKind {
        self.kind
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn status(&self) -> OpeningStatus {
        self.status
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleBranch {
    step: StepId,
    tree: TreeId,
}

impl StaleBranch {
    pub fn new(step: StepId, tree: TreeId) -> StaleBranch {
        StaleBranch { step, tree }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    done: usize,
    total: usize,
}

impl Counts {
    pub fn new(done: usize, total: usize) -> Counts {
        Counts { done, total }
    }

    pub fn with_one_more_done(self) -> Counts {
        Counts {
            done: self.done + 1,
            ..self
        }
    }

    pub fn done(self) -> usize {
        self.done
    }

    pub fn total(self) -> usize {
        self.total
    }

    pub fn is_complete(self) -> bool {
        self.total > 0 && self.done == self.total
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WayBack {
    distance: usize,
    next: Option<TreeId>,
}

impl WayBack {
    pub fn new(distance: usize, next: Option<TreeId>) -> WayBack {
        WayBack { distance, next }
    }

    pub fn with_next(self, next: TreeId) -> WayBack {
        WayBack {
            next: Some(next),
            ..self
        }
    }

    pub fn distance(self) -> usize {
        self.distance
    }

    pub fn next(self) -> Option<TreeId> {
        self.next
    }
}

#[derive(Clone)]
pub struct Account {
    owner: AccountId,
    branches: Branches,
    roadmaps: BTreeMap<TreeId, Roadmap>,
    folders: Folders,
    standings: Standings,
    opened: Opened,
    loops: Loops,
}

impl Account {
    pub fn new(
        owner: AccountId,
        trees: Vec<Tree>,
        roadmaps: Vec<Roadmap>,
    ) -> Result<Account, AccountError> {
        let mut trees_by_id = BTreeMap::new();
        for tree in trees {
            let id = tree.id();
            if trees_by_id.insert(id, tree).is_some() {
                return Err(AccountError::DuplicateTree(id));
            }
        }

        let mut roadmaps_by_tree = BTreeMap::new();
        for roadmap in roadmaps {
            let tree = roadmap.tree();
            if !trees_by_id.contains_key(&tree) {
                return Err(AccountError::RoadmapWithoutTree(tree));
            }
            if roadmaps_by_tree.insert(tree, roadmap).is_some() {
                return Err(AccountError::DuplicateRoadmap(tree));
            }
        }

        let branches = Branches::new(trees_by_id.values().collect());
        let standings = Standings::new(&branches, &roadmaps_by_tree);
        let opened = Opened::new(&branches, &roadmaps_by_tree, &standings, BTreeMap::new());
        let loops = Loops::new(&opened);

        Ok(Account {
            owner,
            branches,
            roadmaps: roadmaps_by_tree,
            folders: Folders::default(),
            standings,
            opened,
            loops,
        })
    }

    pub fn with_folders(self, folders: Folders) -> Account {
        Account { folders, ..self }
    }

    // The account as a reader plans on it: his own marks of `tree` in place of its owner's (C++ README).
    pub fn with_marks(self, tree: TreeId, marks: Vec<Mark>) -> Account {
        let mut roadmaps = self.roadmaps;
        if let Some(roadmap) = roadmaps.remove(&tree) {
            roadmaps.insert(tree, roadmap.with_marks(marks));
        }

        let standings = Standings::new(&self.branches, &roadmaps);
        let opened = Opened::new(&self.branches, &roadmaps, &standings, self.opened.told);
        let loops = Loops::new(&opened);

        Account {
            roadmaps,
            standings,
            opened,
            loops,
            ..self
        }
    }

    // What a read elsewhere says some roadmaps have come to. One that was read here counts from its own steps all the same.
    pub fn with_told(self, told: BTreeMap<TreeId, Counts>) -> Account {
        let opened = Opened::new(&self.branches, &self.roadmaps, &self.standings, told);
        let loops = Loops::new(&opened);

        Account {
            opened,
            loops,
            ..self
        }
    }

    pub fn with_writes(self, writes: &Writes) -> Account {
        let trees_born = writes
            .account()
            .trees()
            .writes()
            .iter()
            .any(|write| self.tree(write.record().id()).is_none());
        let metas_born = writes
            .described_trees()
            .iter()
            .any(|&tree| self.roadmap(tree).and_then(Roadmap::meta).is_none());
        let reseated = trees_born || metas_born || writes.touches_openings();

        let mut roadmaps = self.roadmaps;
        for write in writes.account().trees().writes() {
            let id = write.record().id();
            if self.branches.tree(id).is_none() {
                roadmaps.insert(id, Roadmap::empty(id));
            }
        }

        let branches = self.branches.with_writes(writes.account().trees());
        let roadmaps: BTreeMap<TreeId, Roadmap> = roadmaps
            .into_iter()
            .map(|(tree, roadmap)| (tree, roadmap.with_writes(writes)))
            .collect();
        let folders = self.folders.with_writes(writes.account().folders());
        if !reseated {
            return Account {
                branches,
                roadmaps,
                folders,
                ..self
            };
        }

        let standings = Standings::new(&branches, &roadmaps);
        let opened = Opened::new(&branches, &roadmaps, &standings, self.opened.told);
        let loops = Loops::new(&opened);

        Account {
            branches,
            roadmaps,
            folders,
            standings,
            opened,
            loops,
            ..self
        }
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn trees(&self) -> Vec<&Tree> {
        self.branches.trees()
    }

    pub fn tree(&self, id: TreeId) -> Option<&Tree> {
        self.branches.tree(id)
    }

    pub fn branches(&self) -> &Branches {
        &self.branches
    }

    pub fn roadmap(&self, id: TreeId) -> Option<&Roadmap> {
        self.roadmaps.get(&id)
    }

    pub fn roadmaps(&self) -> Vec<&Roadmap> {
        self.roadmaps.values().collect()
    }

    pub fn folders(&self) -> &Folders {
        &self.folders
    }

    pub fn folder(&self, id: TreeId) -> Option<&Folder> {
        let Standing::Stands { root, .. } = self.standing(id) else {
            return None;
        };
        let filed = self.tree(root)?.folder()?;

        self.folders.read_as(filed)
    }

    pub fn owned_subtree(&self, id: TreeId, step: &StepId) -> Option<TreeId> {
        let seat = Parent::new(id, step.clone());

        self.branches.owned_by(&seat).first().copied()
    }

    pub fn standing(&self, id: TreeId) -> Standing {
        self.standings.standing(id)
    }

    // The root's branch: every tree that stands under it, the root among them, with its depth.
    pub fn branch(&self, root: TreeId) -> BTreeMap<TreeId, usize> {
        self.trees()
            .into_iter()
            .filter_map(|tree| match self.standing(tree.id()) {
                Standing::Stands { root: held, depth } if held == root => Some((tree.id(), depth)),
                Standing::Stands { .. } | Standing::Hidden | Standing::Unknown => None,
            })
            .collect()
    }

    pub fn title(&self, id: TreeId) -> Option<&str> {
        if !self.standing(id).stands() {
            return None;
        }

        match self.tree(id)?.parent() {
            None => self.roadmap(id)?.meta().map(Meta::title),
            Some(parent) => self.roadmap(parent.tree())?.step(parent.step()).map(Step::label),
        }
    }

    pub fn path(&self, id: TreeId) -> Vec<&Parent> {
        if !self.standing(id).stands() {
            return Vec::new();
        }

        let mut path = Vec::new();
        let mut below = self.tree(id);
        while let Some(parent) = below.and_then(Tree::parent) {
            path.push(parent);
            below = self.tree(parent.tree());
        }
        path.reverse();

        path
    }

    pub fn openings(&self, id: TreeId) -> Vec<&Opening> {
        let Some(roadmap) = self.roadmap(id) else {
            return Vec::new();
        };

        roadmap.steps().iter().filter_map(|step| self.opened.opening(id, step.id())).collect()
    }

    pub fn opening(&self, id: TreeId, step: &StepId) -> Option<&Opening> {
        self.opened.opening(id, step)
    }

    pub fn followed_opening(&self, id: TreeId, step: &StepId) -> Option<&Opening> {
        self.opened.followed_opening(id, step)
    }

    pub fn stale_branches(&self, id: TreeId) -> &[StaleBranch] {
        self.opened.stale_branches(id)
    }

    pub fn counts(&self, id: TreeId) -> Option<Counts> {
        self.opened.counts(id)
    }

    pub fn is_complete(&self, id: TreeId) -> bool {
        self.counts(id).is_some_and(Counts::is_complete)
    }

    pub fn completed_steps(&self, id: TreeId) -> Vec<&Step> {
        let Some(roadmap) = self.roadmap(id) else {
            return Vec::new();
        };

        roadmap
            .steps()
            .iter()
            .filter(|step| step.present())
            .filter(|step| match self.followed_opening(id, step.id()) {
                Some(opening) => self.is_complete(opening.tree()),
                None => roadmap.mark(step.id()).is_some_and(Mark::is_complete),
            })
            .collect()
    }

    pub(crate) fn latest_mark(&self, id: TreeId) -> Option<&DatedStamp> {
        self.opened.latest_mark(id)
    }

    // Whether a read elsewhere alone says how far it is, so that nothing here can date it.
    pub(crate) fn is_told(&self, id: TreeId) -> bool {
        self.opened.told.contains_key(&id)
    }

    pub fn loops(&self) -> &[Vec<TreeId>] {
        self.loops.loops()
    }

    pub fn shares_a_loop(&self, first: TreeId, second: TreeId) -> bool {
        self.loops.shares(first, second)
    }

    pub fn opened_by(&self, tree: TreeId) -> BTreeSet<TreeId> {
        let mut openers = BTreeSet::new();
        let mut opened = vec![tree];
        while let Some(below) = opened.pop() {
            for &opener in self.opened.openers(below) {
                if openers.insert(opener) {
                    opened.push(opener);
                }
            }
        }

        openers
    }

    // Every root a change to the tree's counts can move: roots naming it or a tree under it in any state, up the chain.
    pub fn roots_counting(&self, tree: TreeId) -> BTreeSet<TreeId> {
        let mut roots = BTreeSet::new();
        let mut changed = vec![tree];
        while let Some(below) = changed.pop() {
            let held = [below].into_iter().chain(self.branches.under(below));
            for named in held {
                for &opener in self.opened.naming(named) {
                    let root = self.branches.root(opener);
                    if roots.insert(root) {
                        changed.push(root);
                    }
                }
            }
        }

        roots
    }

    pub fn ways_back(&self, target: TreeId) -> BTreeMap<TreeId, WayBack> {
        let mut ways = BTreeMap::new();
        if !self.standing(target).stands() {
            return ways;
        }

        ways.insert(target, WayBack::new(0, None));

        let mut level = vec![target];
        let mut distance = 0;
        while !level.is_empty() {
            distance += 1;
            let mut above = Vec::new();
            for &below in &level {
                for &opener in self.opened.openers(below) {
                    match ways.entry(opener) {
                        Entry::Vacant(way) => {
                            way.insert(WayBack::new(distance, Some(below)));
                            above.push(opener);
                        }
                        Entry::Occupied(mut way) => {
                            let known = *way.get();
                            let smaller_tie = known.distance() == distance
                                && known.next().is_some_and(|next| below < next);
                            if smaller_tie {
                                way.insert(known.with_next(below));
                            }
                        }
                    }
                }
            }
            level = above;
        }

        ways
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Standings {
    standings: BTreeMap<TreeId, Standing>,
}

impl Standings {
    fn new(branches: &Branches, roadmaps: &BTreeMap<TreeId, Roadmap>) -> Standings {
        let mut seated: BTreeMap<TreeId, Vec<(&Tree, &StepId)>> = BTreeMap::new();
        for tree in branches.trees().into_iter().filter(|tree| tree.present()) {
            if let Some(parent) = tree.parent() {
                seated.entry(parent.tree()).or_default().push((tree, parent.step()));
            }
        }

        let mut known: Vec<(&Tree, Standing)> = branches
            .trees()
            .into_iter()
            .filter_map(|tree| {
                let own = Standing::own(tree, roadmaps.get(&tree.id()))?;
                Some((tree, own))
            })
            .collect();

        let mut standings = BTreeMap::new();
        while let Some((tree, standing)) = known.pop() {
            standings.insert(tree.id(), standing);

            let holder = roadmaps.get(&tree.id());
            for &(child, step) in seated.get(&tree.id()).into_iter().flatten() {
                known.push((child, standing.below(holder, step)));
            }
        }

        Standings { standings }
    }

    fn standing(&self, id: TreeId) -> Standing {
        self.standings.get(&id).copied().unwrap_or(Standing::Unknown)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Opened {
    roadmaps: BTreeMap<TreeId, OpenedRoadmap>,
    // Of those alone that were not read here, and of none that is hidden.
    told: BTreeMap<TreeId, Counts>,
    openers: BTreeMap<TreeId, Vec<TreeId>>,
    naming: BTreeMap<TreeId, Vec<TreeId>>,
}

impl Opened {
    fn new(
        branches: &Branches,
        roadmaps: &BTreeMap<TreeId, Roadmap>,
        standings: &Standings,
        mut told: BTreeMap<TreeId, Counts>,
    ) -> Opened {
        let mut opened: BTreeMap<TreeId, OpenedRoadmap> = roadmaps
            .values()
            .filter(|roadmap| standings.standing(roadmap.tree()).stands())
            .map(|roadmap| {
                let opened_roadmap = OpenedRoadmap::new(roadmap, branches, roadmaps, standings);
                (roadmap.tree(), opened_roadmap)
            })
            .collect();
        told.retain(|tree, _| {
            !roadmaps.contains_key(tree) && standings.standing(*tree) != Standing::Hidden
        });

        let mut openers: BTreeMap<TreeId, Vec<TreeId>> = BTreeMap::new();
        let mut naming: BTreeMap<TreeId, Vec<TreeId>> = BTreeMap::new();
        for (&tree, opened_roadmap) in &opened {
            for opening in opened_roadmap.openings().values() {
                naming.entry(opening.tree()).or_default().push(tree);

                let stands = OpeningStatus::standing().contains(&opening.status());
                if stands || told.contains_key(&opening.tree()) {
                    openers.entry(opening.tree()).or_default().push(tree);
                }
            }
        }

        let mut completed: Vec<TreeId> = opened
            .iter()
            .map(|(tree, opened_roadmap)| (tree, opened_roadmap.counts()))
            .chain(told.iter().map(|(tree, &counts)| (tree, counts)))
            .filter(|(_, counts)| counts.is_complete())
            .map(|(&tree, _)| tree)
            .collect();
        while let Some(tree) = completed.pop() {
            let carried = opened.get(&tree).and_then(OpenedRoadmap::latest_mark).cloned();
            for &opener in openers.get(&tree).into_iter().flatten() {
                let Some(opener_roadmap) = opened.get_mut(&opener) else {
                    continue;
                };

                opener_roadmap.complete_opening(carried.clone());
                if opener_roadmap.counts().is_complete() {
                    completed.push(opener);
                }
            }
        }

        Opened {
            roadmaps: opened,
            told,
            openers,
            naming,
        }
    }

    fn opening(&self, tree: TreeId, step: &StepId) -> Option<&Opening> {
        self.roadmaps.get(&tree)?.openings().get(step)
    }

    fn followed_opening(&self, tree: TreeId, step: &StepId) -> Option<&Opening> {
        let opening = self.opening(tree, step)?;

        OpeningStatus::followed().contains(&opening.status()).then_some(opening)
    }

    fn stale_branches(&self, tree: TreeId) -> &[StaleBranch] {
        self.roadmaps.get(&tree).map_or(&[], OpenedRoadmap::stale_branches)
    }

    fn counts(&self, tree: TreeId) -> Option<Counts> {
        let read = self.roadmaps.get(&tree).map(OpenedRoadmap::counts);

        read.or_else(|| self.told.get(&tree).copied())
    }

    fn latest_mark(&self, tree: TreeId) -> Option<&DatedStamp> {
        self.roadmaps.get(&tree)?.latest_mark()
    }

    fn trees(&self) -> Vec<TreeId> {
        self.roadmaps.keys().copied().collect()
    }

    fn openers(&self, tree: TreeId) -> &[TreeId] {
        self.openers.get(&tree).map_or(&[], Vec::as_slice)
    }

    // The standing roadmaps with an opening of the tree in any state, a dangling one included.
    fn naming(&self, tree: TreeId) -> &[TreeId] {
        self.naming.get(&tree).map_or(&[], Vec::as_slice)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OpenedRoadmap {
    openings: BTreeMap<StepId, Opening>,
    stale_branches: Vec<StaleBranch>,
    counts: Counts,
    latest_mark: Option<DatedStamp>,
}

impl OpenedRoadmap {
    fn new(
        roadmap: &Roadmap,
        branches: &Branches,
        roadmaps: &BTreeMap<TreeId, Roadmap>,
        standings: &Standings,
    ) -> OpenedRoadmap {
        let tree = roadmap.tree();
        let present_steps: Vec<&Step> =
            roadmap.steps().iter().filter(|step| step.present()).collect();

        let mut openings = BTreeMap::new();
        let mut stale_branches = Vec::new();
        let mut counts = Counts::new(0, present_steps.len());
        let mut latest_mark: Option<DatedStamp> = None;
        for step in present_steps {
            let subtree = step.branch().map(Branch::tree);
            let hidden =
                subtree.is_some_and(|subtree| standings.standing(subtree) == Standing::Hidden);
            let moved_away = subtree
                .and_then(|subtree| branches.tree(subtree))
                .is_some_and(|child| child.present() && !child.sits_at(tree, step.id()));
            let stale = hidden || moved_away;
            if let Some(subtree) = subtree.filter(|_| stale) {
                stale_branches.push(StaleBranch::new(step.id().clone(), subtree));
            }

            let live_subtree = subtree.filter(|_| !stale);
            let pointer = roadmap.pointer(step.id()).filter(|pointer| pointer.present());
            let target = match (live_subtree, pointer) {
                (Some(subtree), _) => Some((OpeningKind::Subtree, subtree)),
                (None, Some(pointer)) => Some((OpeningKind::Pointer, pointer.opens())),
                (None, None) => None,
            };
            if let Some((kind, target)) = target {
                let status =
                    OpeningStatus::new(standings.standing(target), roadmaps.contains_key(&target));
                let opening = Opening::new(step.id().clone(), kind, target, status);
                openings.insert(step.id().clone(), opening);
                if OpeningStatus::followed().contains(&status) {
                    continue;
                }
            }

            let Some(mark) = roadmap.mark(step.id()).filter(|mark| mark.is_complete()) else {
                continue;
            };
            counts = counts.with_one_more_done();

            let Some(stamp) = mark.stamp().minted() else {
                continue;
            };
            let marked = DatedStamp::new(stamp.clone(), mark.at());
            latest_mark = DatedStamp::latest(latest_mark, Some(marked));
        }

        OpenedRoadmap {
            openings,
            stale_branches,
            counts,
            latest_mark,
        }
    }

    fn openings(&self) -> &BTreeMap<StepId, Opening> {
        &self.openings
    }

    fn stale_branches(&self) -> &[StaleBranch] {
        &self.stale_branches
    }

    fn counts(&self) -> Counts {
        self.counts
    }

    fn latest_mark(&self) -> Option<&DatedStamp> {
        self.latest_mark.as_ref()
    }

    fn complete_opening(&mut self, carried: Option<DatedStamp>) {
        self.counts = self.counts.with_one_more_done();
        self.latest_mark = DatedStamp::latest(self.latest_mark.take(), carried);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Loops {
    loops: Vec<Vec<TreeId>>,
    loop_by_tree: BTreeMap<TreeId, usize>,
}

impl Loops {
    fn new(opened: &Opened) -> Loops {
        let trees = opened.trees();
        let positions: BTreeMap<TreeId, usize> =
            trees.iter().enumerate().map(|(position, &tree)| (tree, position)).collect();
        let opened_by: Vec<Vec<usize>> = trees
            .iter()
            .map(|&tree| {
                let openers = opened.openers(tree);
                openers.iter().filter_map(|opener| positions.get(opener).copied()).collect()
            })
            .collect();

        let mut loops: Vec<Vec<TreeId>> = Components::cycles(&opened_by)
            .into_iter()
            .map(|cycle| {
                let mut members: Vec<TreeId> =
                    cycle.into_iter().map(|position| trees[position]).collect();
                members.sort();
                members
            })
            .collect();
        loops.sort();

        let mut loop_by_tree = BTreeMap::new();
        for (index, members) in loops.iter().enumerate() {
            for &tree in members {
                loop_by_tree.insert(tree, index);
            }
        }

        Loops {
            loops,
            loop_by_tree,
        }
    }

    fn loops(&self) -> &[Vec<TreeId>] {
        &self.loops
    }

    fn shares(&self, first: TreeId, second: TreeId) -> bool {
        let first_loop = self.loop_by_tree.get(&first);
        let second_loop = self.loop_by_tree.get(&second);

        first_loop.is_some() && first_loop == second_loop
    }
}

#[cfg(test)]
mod tests {
    use crate::folders::FolderName;
    use crate::ids::{FolderId, FracKey};
    use crate::intent::{
        AccountWrites, MetaRegister, OverlayWrites, RoadmapWrites, StepRegister, TreeRegister,
        Write,
    };
    use crate::records::Pointer;
    use crate::time::RecordStamp;

    use super::*;

    #[test]
    fn a_step_owns_the_live_tree_seated_at_it_whatever_its_branch_names() {
        let holder = TreeId::new("t_0000000000000001").unwrap();
        let seated = TreeId::new("t_0000000000000002").unwrap();
        let moved = TreeId::new("t_0000000000000003").unwrap();
        let dead = TreeId::new("t_0000000000000004").unwrap();
        let younger = TreeId::new("t_0000000000000005").unwrap();
        let step = |id: &str| StepId::new(id).unwrap();
        let new_step =
            |id: &str| Step::new(step(id), RecordStamp::Unstamped).with_ord(FracKey::new("a0"));

        let trees = vec![
            Tree::new(holder, None),
            Tree::new(seated, Some(Parent::new(holder, step("Big task")))),
            Tree::new(moved, Some(Parent::new(holder, step("Other task")))),
            Tree::new(dead, Some(Parent::new(holder, step("Small task")))).with_present(false),
            Tree::new(younger, Some(Parent::new(holder, step("Other task")))),
        ];
        let steps = vec![
            new_step("Big task"),
            new_step("Small task").with_branch(Some(Branch::new(moved, RecordStamp::Unstamped))),
            new_step("Other task"),
        ];
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmaps =
            vec![Roadmap::new(holder, meta, steps, vec![], vec![], vec![], vec![]).unwrap()];
        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();

        let owned = ["Big task", "Small task", "Other task"]
            .map(|label| account.owned_subtree(holder, &step(label)));

        assert_eq!(owned, [Some(seated), None, Some(moved)]);
    }

    #[test]
    fn a_step_whose_branch_names_a_tree_seated_elsewhere_opens_its_pointer_whether_or_not_that_tree_is_read()
     {
        let holder = TreeId::new("t_0000000000000001").unwrap();
        let seated_elsewhere = TreeId::new("t_0000000000000002").unwrap();
        let pointed = TreeId::new("t_0000000000000003").unwrap();
        let other_holder = TreeId::new("t_0000000000000004").unwrap();
        let step = |id: &str| StepId::new(id).unwrap();

        let trees = vec![
            Tree::new(holder, None),
            Tree::new(
                seated_elsewhere,
                Some(Parent::new(other_holder, step("Small task"))),
            ),
            Tree::new(pointed, None),
            Tree::new(other_holder, None),
        ];
        let branch = Branch::new(seated_elsewhere, RecordStamp::Unstamped);
        let steps = vec![
            Step::new(step("Big task"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_branch(Some(branch)),
        ];
        let pointers = vec![Pointer::new(
            step("Big task"),
            pointed,
            RecordStamp::Unstamped,
        )];
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmaps =
            vec![Roadmap::new(holder, meta, steps, vec![], vec![], vec![], pointers).unwrap()];
        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();

        let openings: Vec<(OpeningKind, TreeId)> = account
            .openings(holder)
            .iter()
            .map(|opening| (opening.kind(), opening.tree()))
            .collect();

        assert_eq!(openings, [(OpeningKind::Pointer, pointed)]);
    }

    #[test]
    fn a_write_that_seats_nothing_keeps_what_a_full_rebuild_derives_and_one_that_seats_a_tree_rebuilds()
     {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let other = TreeId::new("t_0000000000000003").unwrap();
        let born = TreeId::new("t_0000000000000009").unwrap();
        let work = FolderId::new("f_0000000000000001").unwrap();

        let step = |id: &str| StepId::new(id).unwrap();
        let new_step =
            |id: &str| Step::new(step(id), RecordStamp::Unstamped).with_ord(FracKey::new("a0"));
        let opening =
            |id: &str, opens: TreeId| vec![Pointer::new(step(id), opens, RecordStamp::Unstamped)];
        let folders = || {
            Folders::new(vec![
                Folder::new(work, RecordStamp::Unstamped, FolderName::new("Work")),
                Folder::new(
                    FolderId::new("f_0000000000000002").unwrap(),
                    RecordStamp::Unstamped,
                    FolderName::new("work"),
                ),
            ])
            .unwrap()
        };
        let account = |filed: Option<FolderId>, guide: &str, extra: Vec<Tree>| {
            let meta = |title: &str| Some(Meta::new(title.to_owned()));
            let root_meta = Some(Meta::new("Original".to_owned()).with_guide(guide.to_owned()));
            let holder_steps = vec![
                new_step("Big task")
                    .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped))),
                new_step("Small task"),
            ];
            let mut roadmaps = vec![
                Roadmap::new(
                    root,
                    root_meta,
                    holder_steps,
                    vec![],
                    vec![],
                    vec![],
                    opening("Small task", other),
                )
                .unwrap(),
                Roadmap::new(
                    subtree,
                    meta("Inner"),
                    vec![],
                    vec![],
                    vec![],
                    vec![],
                    vec![],
                )
                .unwrap(),
                Roadmap::new(
                    other,
                    meta("Other"),
                    vec![new_step("Other task")],
                    vec![],
                    vec![],
                    vec![],
                    opening("Other task", root),
                )
                .unwrap(),
            ];
            roadmaps.extend(extra.iter().map(|tree| Roadmap::empty(tree.id())));

            let mut trees = vec![
                Tree::new(root, None).with_folder(filed),
                Tree::new(subtree, Some(Parent::new(root, step("Big task")))),
                Tree::new(other, None),
            ];
            trees.extend(extra);

            Account::new(AccountId::new("John Doe"), trees, roadmaps)
                .unwrap()
                .with_folders(folders())
        };

        let mut filed = AccountWrites::default();
        filed.add_tree(Write::new(
            Tree::new(root, None).with_folder(Some(work)),
            &[TreeRegister::Folder],
        ));
        let mut guided = RoadmapWrites::default();
        guided.add_meta(Write::new(
            Meta::new("Original".to_owned()).with_guide("Weekly.".to_owned()),
            &[MetaRegister::Guide],
        ));
        let narrowed_writes =
            Writes::new(root, guided, OverlayWrites::default()).with_account(filed);

        let mut planted = AccountWrites::default();
        planted.add_tree(Write::new(
            Tree::new(born, None).with_folder(Some(work)),
            &[TreeRegister::Folder],
        ));
        let born_writes = Writes::default().with_account(planted);

        let mut reseated = AccountWrites::default();
        reseated.add_tree(Write::new(
            Tree::new(subtree, Some(Parent::new(root, step("Small task")))),
            &[TreeRegister::Parent],
        ));
        let moved_writes = Writes::default().with_account(reseated);

        let narrowed = account(None, "", vec![]).with_writes(&narrowed_writes);
        let rebuilt = account(Some(work), "Weekly.", vec![]);

        assert!(!narrowed_writes.touches_openings());
        assert_eq!(narrowed.loops().len(), 1);
        assert_eq!(narrowed.branches, rebuilt.branches);
        assert_eq!(narrowed.standings, rebuilt.standings);
        assert_eq!(narrowed.opened, rebuilt.opened);
        assert_eq!(narrowed.loops, rebuilt.loops);
        assert_eq!(narrowed.folders, rebuilt.folders);

        let with_born = account(None, "", vec![]).with_writes(&born_writes);
        let rebuilt_with_born = account(
            None,
            "",
            vec![Tree::new(born, None).with_folder(Some(work))],
        );

        assert_eq!(with_born.standings, rebuilt_with_born.standings);
        assert_eq!(with_born.opened, rebuilt_with_born.opened);

        let moved = account(None, "", vec![]).with_writes(&moved_writes);

        assert_eq!(
            moved.stale_branches(root),
            [StaleBranch::new(step("Big task"), subtree)]
        );
    }

    #[test]
    fn a_tree_is_opened_by_every_roadmap_whose_completion_it_moves_up_the_chain() {
        let id = |number: u64| TreeId::new(&format!("t_{number:016x}")).unwrap();
        let step = |id: &str| StepId::new(id).unwrap();
        let roadmap = |tree: TreeId, steps: Vec<Step>, pointers: Vec<Pointer>| {
            let meta = Some(Meta::new("Original".to_owned()));
            Roadmap::new(tree, meta, steps, vec![], vec![], vec![], pointers).unwrap()
        };
        let pointing = |tree: TreeId, label: &str, opens: TreeId| {
            roadmap(
                tree,
                vec![Step::new(step(label), RecordStamp::Unstamped).with_ord(FracKey::new("a0"))],
                vec![Pointer::new(step(label), opens, RecordStamp::Unstamped)],
            )
        };

        let trees = vec![
            Tree::new(id(1), None),
            Tree::new(id(2), None),
            Tree::new(id(3), None),
            Tree::new(id(4), None),
            Tree::new(id(5), Some(Parent::new(id(4), step("Big task")))),
            Tree::new(id(6), None),
        ];
        let holder = roadmap(
            id(4),
            vec![
                Step::new(step("Big task"), RecordStamp::Unstamped)
                    .with_ord(FracKey::new("a0"))
                    .with_branch(Some(Branch::new(id(5), RecordStamp::Unstamped))),
            ],
            vec![],
        );
        let stale = roadmap(
            id(6),
            vec![Step::new(step("Old task"), RecordStamp::Unstamped).with_ord(FracKey::new("a0"))],
            vec![Pointer::new(step("Old task"), id(1), RecordStamp::Unstamped).with_present(false)],
        );
        let roadmaps = vec![
            roadmap(id(1), vec![], vec![]),
            pointing(id(2), "Learn the goal", id(1)),
            pointing(id(3), "Learn the plan", id(2)),
            holder,
            pointing(id(5), "Learn the goal", id(1)),
            stale,
        ];
        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();

        let goal = account.opened_by(id(1));
        let plan = account.opened_by(id(3));

        assert_eq!(goal, BTreeSet::from([id(2), id(3), id(4), id(5)]));
        assert_eq!(plan, BTreeSet::new());
    }

    #[test]
    fn an_account_after_a_write_that_ends_a_step_no_longer_counts_what_the_step_opened() {
        let goal = TreeId::new("t_0000000000000001").unwrap();
        let plan = TreeId::new("t_0000000000000002").unwrap();
        let big_task = Step::new(StepId::new("Big task").unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"));

        let trees = vec![Tree::new(goal, None), Tree::new(plan, None)];
        let meta = Some(Meta::new("Original".to_owned()));
        let pointers = vec![Pointer::new(
            big_task.id().clone(),
            goal,
            RecordStamp::Unstamped,
        )];
        let roadmaps = vec![
            Roadmap::new(goal, meta.clone(), vec![], vec![], vec![], vec![], vec![]).unwrap(),
            Roadmap::new(
                plan,
                meta,
                vec![big_task.clone()],
                vec![],
                vec![],
                vec![],
                pointers,
            )
            .unwrap(),
        ];
        let account = Account::new(AccountId::new("john-doe"), trees, roadmaps).unwrap();

        let mut ended = RoadmapWrites::default();
        ended.add_step(Write::new(
            big_task.with_present(false),
            &[StepRegister::Life],
        ));
        let writes = Writes::new(plan, ended, OverlayWrites::default());

        let openers_before = account.opened_by(goal);
        let openers_after = account.with_writes(&writes).opened_by(goal);

        assert_eq!(openers_before, BTreeSet::from([plan]));
        assert_eq!(openers_after, BTreeSet::new());
    }

    #[test]
    fn an_account_after_a_write_that_takes_a_step_s_branch_no_longer_counts_the_subtree_under_it() {
        let holder = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let big_task = Step::new(StepId::new("Big task").unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped)));

        let trees = vec![
            Tree::new(holder, None),
            Tree::new(subtree, Some(Parent::new(holder, big_task.id().clone()))),
        ];
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmaps = vec![
            Roadmap::new(
                holder,
                meta.clone(),
                vec![big_task.clone()],
                vec![],
                vec![],
                vec![],
                vec![],
            )
            .unwrap(),
            Roadmap::new(subtree, meta, vec![], vec![], vec![], vec![], vec![]).unwrap(),
        ];
        let account = Account::new(AccountId::new("john-doe"), trees, roadmaps).unwrap();

        let mut unhung = RoadmapWrites::default();
        unhung.add_step(Write::new(
            big_task.with_branch(None),
            &[StepRegister::Branch],
        ));
        let writes = Writes::new(holder, unhung, OverlayWrites::default());

        let openers_before = account.opened_by(subtree);
        let openers_after = account.with_writes(&writes).opened_by(subtree);

        assert_eq!(openers_before, BTreeSet::from([holder]));
        assert_eq!(openers_after, BTreeSet::new());
    }

    #[test]
    fn a_root_stands_once_a_write_lands_its_meta_and_a_tree_born_by_a_write_holds_an_empty_roadmap()
    {
        let held = TreeId::new("t_0000000000000001").unwrap();
        let born = TreeId::new("t_0000000000000002").unwrap();
        let trees = vec![Tree::new(held, None)];
        let roadmaps =
            vec![Roadmap::new(held, None, vec![], vec![], vec![], vec![], vec![]).unwrap()];
        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();

        let mut meta = RoadmapWrites::default();
        meta.add_meta(Write::new(
            Meta::new("Original".to_owned()),
            &[MetaRegister::Title],
        ));
        let described = Writes::new(held, meta, OverlayWrites::default());

        let mut tree = AccountWrites::default();
        tree.add_tree(Write::new(Tree::new(born, None), &[TreeRegister::Life]));
        let planted = Writes::default().with_account(tree);

        let standing_before = account.standing(held);
        let described_account = account.with_writes(&described);

        assert_eq!(standing_before, Standing::Hidden);
        assert_eq!(
            described_account.standing(held),
            Standing::Stands {
                root: held,
                depth: 0
            }
        );
        assert_eq!(described_account.title(held), Some("Original"));

        let planted_account = described_account.with_writes(&planted);

        assert_eq!(planted_account.standing(born), Standing::Hidden);
        assert_eq!(
            planted_account.roadmap(born).map(Roadmap::steps),
            Some(&[][..])
        );
    }

    #[test]
    fn an_account_refuses_records_it_cannot_place() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let goal = TreeId::new("t_0000000000000002").unwrap();
        let empty_roadmap = |tree: TreeId| {
            Roadmap::new(tree, None, vec![], vec![], vec![], vec![], vec![]).unwrap()
        };

        let owner = || AccountId::new("John Doe");

        let tree_twice = Account::new(
            owner(),
            vec![Tree::new(home, None), Tree::new(home, None)],
            vec![],
        );
        let roadmap_twice = Account::new(
            owner(),
            vec![Tree::new(home, None)],
            vec![empty_roadmap(home), empty_roadmap(home)],
        );
        let roadmap_alone = Account::new(
            owner(),
            vec![Tree::new(home, None)],
            vec![empty_roadmap(goal)],
        );

        let refusals = [tree_twice, roadmap_twice, roadmap_alone]
            .map(|refused| refused.map(|_| ()).map_err(|error| error.to_string()));

        assert_eq!(
            refusals,
            [
                Err("two tree records hold the id t_0000000000000001".to_owned()),
                Err("two roadmaps are read for the tree t_0000000000000001".to_owned()),
                Err("a roadmap is read for the tree t_0000000000000002, and the account holds no record of it".to_owned()),
            ]
        );
    }
}
