use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::account::{Account, Opening, OpeningStatus, Standing};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::intent::Writes;
use product_roadmap::reads::progress::Progress;
use product_roadmap::records::{Life, Mark, Step};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::EpochMillis;

use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::stamps::RecordStamps;
use crate::coach::standing_roadmap::StandingRoadmap;
use crate::held::RoadmapDates;
use crate::list::{Listing, RoadmapList};
use crate::step::workspace::Workspaces;

// What the phone holds beside a roadmap itself: what its person set over it, and what is known of it before all of it has come.
#[derive(Clone, Default)]
pub struct RoadmapCopy {
    is_read_only: bool,
    title: Option<String>,
    dates: RoadmapDates,
    leaving: BTreeSet<StepId>,
    workspaces: Workspaces,
    stamps: Vec<RecordStamps>,
}

impl RoadmapCopy {
    pub fn new(title: Option<String>, dates: RoadmapDates) -> RoadmapCopy {
        RoadmapCopy {
            title,
            dates,
            ..RoadmapCopy::default()
        }
    }

    // One of somebody else's, which the person only reads.
    pub fn read_only(self) -> RoadmapCopy {
        RoadmapCopy {
            is_read_only: true,
            ..self
        }
    }

    // The steps under a delete the person can still undo.
    pub fn with_leaving(self, leaving: BTreeSet<StepId>) -> RoadmapCopy {
        RoadmapCopy { leaving, ..self }
    }

    pub fn with_workspaces(self, workspaces: Workspaces) -> RoadmapCopy {
        RoadmapCopy { workspaces, ..self }
    }

    pub fn with_stamps(self, stamps: Vec<RecordStamps>) -> RoadmapCopy {
        RoadmapCopy { stamps, ..self }
    }

    pub fn is_own(&self) -> bool {
        !self.is_read_only
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn leaving(&self) -> &BTreeSet<StepId> {
        &self.leaving
    }

    pub fn workspaces(&self) -> &Workspaces {
        &self.workspaces
    }

    pub fn stamps(&self) -> &[RecordStamps] {
        &self.stamps
    }
}

// The roadmaps of a phone as its screens show them, read in one turn of the store, which is all that Coach reads and writes over.
#[derive(Clone)]
pub struct StandingRoadmaps {
    account: Account,
    copies: BTreeMap<TreeId, RoadmapCopy>,
    // Whether the person's whole list has come, so that a roadmap not on it is none of theirs.
    is_whole: bool,
    completions: BTreeMap<TreeId, BTreeMap<StepId, Option<EpochMillis>>>,
    waiting: BTreeSet<TreeId>,
}

impl StandingRoadmaps {
    pub fn new(
        account: Account,
        copies: BTreeMap<TreeId, RoadmapCopy>,
        is_whole: bool,
    ) -> StandingRoadmaps {
        let mut standing = StandingRoadmaps {
            account,
            copies,
            is_whole,
            completions: BTreeMap::new(),
            waiting: BTreeSet::new(),
        };

        let trees: Vec<TreeId> =
            standing.account.roadmaps().iter().map(|held| held.tree()).collect();
        standing.completions = trees.iter().map(|&tree| (tree, standing.completed(tree))).collect();
        standing.waiting = standing.waiting_roadmaps();
        standing
    }

    // As they stand once these are written too.
    pub fn with_writes(self, writes: &Writes) -> StandingRoadmaps {
        let account = self.account.with_writes(writes);
        if writes.touches_openings() {
            return StandingRoadmaps::new(account, self.copies, self.is_whole);
        }

        StandingRoadmaps { account, ..self }
    }

    // As they stand once every delete that waits for its Undo is over.
    pub fn without_leaving(self) -> StandingRoadmaps {
        let copies = self.copies.into_iter();
        let copies = copies.map(|(tree, copy)| (tree, copy.with_leaving(BTreeSet::new())));

        StandingRoadmaps {
            copies: copies.collect(),
            ..self
        }
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    pub fn copy(&self, tree: TreeId) -> Option<&RoadmapCopy> {
        self.copies.get(&tree)
    }

    // The steps a roadmap shows as done, each with its date where it has one.
    pub fn completions(&self, tree: TreeId) -> Option<&BTreeMap<StepId, Option<EpochMillis>>> {
        self.completions.get(&tree)
    }

    // The person's own roadmaps in the order their list shows them.
    pub fn listings(&self) -> Vec<Listing> {
        let own = self.copies.iter().filter(|(_, copy)| copy.is_own());
        let own = own.map(|(&tree, copy)| (tree, copy.dates)).collect();

        RoadmapList::new(&self.account, &own).listings().to_vec()
    }

    // The roadmap a call names, where the person owns it or the conversation is about it, and all of it is here.
    pub fn open(
        &self,
        named: &str,
        about: Option<TreeId>,
    ) -> Result<StandingRoadmap<'_>, CoachRefusal> {
        let refused = |code| CoachRefusal::naming(code, named);
        let tree = TreeId::new(named).map_err(|_| refused(RefusalCode::InvalidInput))?;

        let is_own = self.copy(tree).is_some_and(RoadmapCopy::is_own);
        if !is_own && about != Some(tree) {
            return Err(refused(match self.is_whole {
                true => RefusalCode::UnknownRoadmap,
                false => RefusalCode::RoadmapUnavailable,
            }));
        }

        match self.account.standing(tree) {
            Standing::Stands { .. } => {}
            Standing::Hidden => return Err(refused(RefusalCode::UnknownRoadmap)),
            Standing::Unknown => return Err(refused(RefusalCode::RoadmapUnavailable)),
        }
        let roadmap = self.account.roadmap(tree).zip(self.copy(tree));
        let (roadmap, copy) = roadmap.ok_or(refused(RefusalCode::RoadmapUnavailable))?;
        Ok(StandingRoadmap::new(self, roadmap, copy))
    }

    // The same for a write to steps of it: the person's own roadmap, which the conversation is about. A step whose delete can still be undone is left alone.
    pub fn writable(
        &self,
        named: &str,
        about: Option<TreeId>,
        steps: &[&str],
    ) -> Result<StandingRoadmap<'_>, CoachRefusal> {
        let roadmap = self.open(named, about)?;

        let leaving = roadmap.copy().leaving();
        let is_leaving = |step: &&&str| leaving.iter().any(|leaving| leaving.as_str() == **step);
        if let Some(leaving) = steps.iter().find(is_leaving) {
            return Err(CoachRefusal::naming(RefusalCode::RoadmapNotReady, leaving));
        }
        if !roadmap.copy().is_own() {
            return Err(CoachRefusal::naming(RefusalCode::NotOwner, named));
        }
        if about != Some(roadmap.tree()) {
            return Err(CoachRefusal::naming(RefusalCode::OutOfScope, named));
        }
        Ok(roadmap)
    }

    // Whether a step is done or not waits on a roadmap that has not come, or on one that waits so itself.
    pub fn waits_on_missing(&self, roadmap: &Roadmap, opening: &Opening) -> bool {
        if self.told(roadmap, opening).is_some() {
            return false;
        }

        match opening.status() {
            OpeningStatus::Dangling => false,
            OpeningStatus::Unread | OpeningStatus::Unknown => true,
            OpeningStatus::Loaded => self.waiting.contains(&opening.tree()),
        }
    }

    // What the server said of a step that opens a roadmap not here, on a roadmap of somebody else's: its mark is all there is to go by.
    fn told<'a>(&self, roadmap: &'a Roadmap, opening: &Opening) -> Option<&'a Mark> {
        let is_own = self.copy(roadmap.tree()).is_none_or(RoadmapCopy::is_own);
        let is_missing = match opening.status() {
            OpeningStatus::Unread | OpeningStatus::Unknown => true,
            OpeningStatus::Loaded | OpeningStatus::Dangling => false,
        };

        (!is_own && is_missing).then(|| roadmap.mark(opening.step())).flatten()
    }

    fn completed(&self, tree: TreeId) -> BTreeMap<StepId, Option<EpochMillis>> {
        let progress = Progress::new(&self.account, tree);
        let dated = progress.iter().flat_map(Progress::completed);
        let mut completed: BTreeMap<StepId, Option<EpochMillis>> =
            dated.map(|dated| (dated.step().clone(), dated.at())).collect();

        if let Some(roadmap) = self.account.roadmap(tree) {
            let openings = self.account.openings(tree).into_iter();
            let told = openings.filter_map(|opening| self.told(roadmap, opening));
            let told = told.filter(|mark| mark.is_complete());
            completed.extend(told.map(|mark| (mark.step().clone(), mark.at())));
        }
        completed
    }

    // The roadmaps not done whose every step left opens one that has not come, or one of these in turn. Grown from those that wait on a missing one themselves, so roadmaps that wait only on each other are plainly not done.
    fn waiting_roadmaps(&self) -> BTreeSet<TreeId> {
        let mut unsettled = Vec::new();
        for roadmap in self.account.roadmaps() {
            let tree = roadmap.tree();
            let openings: BTreeMap<&StepId, &Opening> = self
                .account
                .openings(tree)
                .into_iter()
                .map(|opening| (opening.step(), opening))
                .collect();
            let done = self.completions.get(&tree);
            let left = roadmap.steps().iter().filter(|step| step.present()).map(Step::id);
            let left: Vec<&StepId> =
                left.filter(|step| !done.is_some_and(|done| done.contains_key(step))).collect();

            let opened: Option<Vec<&Opening>> = left
                .iter()
                .map(|step| {
                    let opening = openings.get(step).copied();
                    opening.filter(|opening| {
                        opening.status() != OpeningStatus::Dangling
                            && self.told(roadmap, opening).is_none()
                    })
                })
                .collect();
            unsettled
                .extend(opened.filter(|opened| !opened.is_empty()).map(|opened| (tree, opened)));
        }

        let mut waiting = BTreeSet::new();
        loop {
            let found: Vec<TreeId> = unsettled
                .iter()
                .filter(|(tree, _)| !waiting.contains(tree))
                .filter(|(_, opened)| {
                    opened.iter().all(|opening| {
                        opening.status() != OpeningStatus::Loaded
                            || waiting.contains(&opening.tree())
                    })
                })
                .map(|&(tree, _)| tree)
                .collect();
            if found.is_empty() {
                return waiting;
            }
            waiting.extend(found);
        }
    }
}
