use std::collections::BTreeSet;

use product_roadmap::errors::Capacity;
use product_roadmap::ids::{KindId, StepId, TreeId};
use product_roadmap::intent::StepRegister;
use product_roadmap::reads::legend::{Legend, LegendEntry};
use product_roadmap::records::{Hue, Step};
use product_roadmap::roadmap::Roadmap;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::proposals::base::{BaseRegister, StampBook};
use crate::coach::proposals::change::{Change, NewStep};
use crate::coach::proposals::change_writes::{ChangeWrites, RecordChange};
use crate::coach::proposals::sent_change::SentChange;
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::stamps::StampedRecord;
use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};
use crate::coach::turn_reads::TurnReads;

// A step that a proposal removes, by what goes with it.
#[derive(Clone)]
pub struct Removal {
    step: StepId,
    label: String,
    description_chars: usize,
    links: usize,
    is_done: bool,
}

impl Removal {
    fn new(step: &Step, is_done: bool) -> Removal {
        Removal {
            step: step.id().clone(),
            label: step.label().to_owned(),
            description_chars: step.description().chars().count(),
            links: step.links().len(),
            is_done,
        }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    // Under the id it has in the record, where the proposal itself added it.
    pub fn json(&self, id: &str) -> Json {
        ObjectBuilder::new()
            .str("nodeId", id)
            .str("label", &self.label)
            .count("descriptionChars", self.description_chars as u64)
            .count("links", self.links as u64)
            .bool("done", self.is_done)
            .object()
    }
}

// A kind of the roadmap's own that takes another hue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recolor {
    kind: KindId,
    hue: Hue,
}

impl Recolor {
    pub fn new(kind: KindId, hue: Hue) -> Recolor {
        Recolor { kind, hue }
    }

    pub fn kind(&self) -> &KindId {
        &self.kind
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }
}

// A set of changes made one after another over a copy of the roadmap, each held to the roadmap as those before it leave it. None of it is written.
pub struct ProposalFold<'s> {
    tree: TreeId,
    before: &'s Roadmap,
    book: StampBook<'s>,
    // What the turn that proposes has read. A record that is folded again has no turn behind it.
    reads: Option<(&'s TurnReads, StampBook<'s>)>,
    after: StandingRoadmaps,
    // The new steps and kinds of the changes so far.
    given: BTreeSet<String>,
    base: Vec<BaseRegister>,
    touched: BTreeSet<(StampedRecord, Box<str>)>,
    removals: Vec<Removal>,
    recolors: Vec<Recolor>,
}

impl<'s> ProposalFold<'s> {
    pub fn new(
        roadmaps: &'s StandingRoadmaps,
        tree: TreeId,
        reads: Option<&'s TurnReads>,
    ) -> Result<ProposalFold<'s>, CoachRefusal> {
        let unavailable = || CoachRefusal::naming(RefusalCode::RoadmapUnavailable, &tree.text());
        let before = roadmaps.account().roadmap(tree).ok_or_else(unavailable)?;
        let copy = roadmaps.copy(tree).ok_or_else(unavailable)?;

        Ok(ProposalFold {
            tree,
            before,
            book: StampBook::new(tree, copy.stamps()),
            reads: reads.map(|reads| (reads, StampBook::new(tree, reads.seen()))),
            after: roadmaps.clone(),
            given: BTreeSet::new(),
            base: Vec::new(),
            touched: BTreeSet::new(),
            removals: Vec::new(),
            recolors: Vec::new(),
        })
    }

    // The changes a record keeps, over the roadmap as it stands now.
    pub fn of_record(
        roadmaps: &'s StandingRoadmaps,
        tree: TreeId,
        changes: &[Json],
    ) -> Result<ProposalFold<'s>, CoachRefusal> {
        let fold = ProposalFold::new(roadmaps, tree, None)?;

        changes.iter().enumerate().try_fold(fold, |fold, (at, change)| {
            let change = Change::new(change).map_err(|refusal| refusal.with_place(at))?;
            fold.with(&change).map_err(|refusal| refusal.with_place(at))
        })
    }

    // With one more change, or why the roadmap as it stands by then does not take it.
    pub fn with(self, change: &Change) -> Result<ProposalFold<'s>, CoachRefusal> {
        let roadmap = self.roadmap()?;
        self.refuse_names(change, roadmap)?;

        let writes = ChangeWrites::new(change, roadmap, &self.after)?;
        self.refuse_growth(&writes, roadmap)?;
        let refused = |code| CoachRefusal::naming(code, change.subject());
        if let Some(code) = writes.refusal() {
            return Err(refused(code));
        }

        // A loop is told of before what is wrong beside it, and shows only once the links are made.
        let giving = change.new_steps().into_iter().map(|step| step.id().as_str());
        let giving = giving.chain(change.new_kind().map(KindId::as_str));
        let giving: BTreeSet<String> = giving.map(str::to_owned).collect();
        let registers = self.registers(change, &writes, &giving);
        let refusal = self.refusal(change, &writes, &registers, roadmap);
        let removed = writes.removed().and_then(|step| roadmap.step(step));
        let removed = removed.map(|step| Removal::new(step, self.is_done(step.id())));
        let account_writes = writes.writes(roadmap);
        let after = self.after.with_writes(&account_writes);
        let changed = after.account().roadmap(self.tree);
        if changed.is_some_and(|roadmap| ChangeWrites::closes_loop(roadmap, writes.made_links())) {
            return Err(refused(RefusalCode::ClosesCycle));
        }
        if let Some(refusal) = refusal {
            return Err(refusal);
        }

        let mut fold = ProposalFold { after, ..self };
        for register in registers {
            let part = (register.record(fold.tree), register.name().into());
            if fold.touched.insert(part) {
                fold.base.push(register);
            }
        }
        fold.removals.extend(removed);
        if let Change::RecolorKind { kind, hue } = change
            && !fold.given.contains(kind.as_str())
        {
            fold.recolors.push(Recolor::new(kind.clone(), *hue));
        }
        fold.given.extend(giving);
        Ok(fold)
    }

    pub fn before(&self) -> &'s Roadmap {
        self.before
    }

    // The roadmaps as the changes leave them.
    pub fn after(&self) -> &StandingRoadmaps {
        &self.after
    }

    pub fn roadmap(&self) -> Result<&Roadmap, CoachRefusal> {
        let unavailable =
            || CoachRefusal::naming(RefusalCode::RoadmapUnavailable, &self.tree.text());

        self.after.account().roadmap(self.tree).ok_or_else(unavailable)
    }

    // Every part of the roadmap that the changes go by, in the order they come to it.
    pub fn base(&self) -> &[BaseRegister] {
        &self.base
    }

    pub fn removals(&self) -> &[Removal] {
        &self.removals
    }

    pub fn recolors(&self) -> &[Recolor] {
        &self.recolors
    }

    // Whether a step or a kind is one the changes add.
    pub fn is_given(&self, id: &str) -> bool {
        self.given.contains(id)
    }

    fn is_done(&self, step: &StepId) -> bool {
        self.after.completions(self.tree).is_some_and(|done| done.contains_key(step))
    }

    // A step the person could still bring back is left alone, a new one takes no id in use, and every other is one that shows.
    fn refuse_names(&self, change: &Change, roadmap: &Roadmap) -> Result<(), CoachRefusal> {
        let steps = change.steps_named();
        let leaving = self.after.copy(self.tree).map(RoadmapCopy::leaving);
        let is_leaving = |step: &&&StepId| leaving.is_some_and(|leaving| leaving.contains(**step));
        if let Some(leaving) = steps.iter().find(is_leaving) {
            return Err(CoachRefusal::naming(
                RefusalCode::RoadmapNotReady,
                leaving.as_str(),
            ));
        }

        let mut new_steps = change.new_steps().into_iter().map(NewStep::id);
        let taken = new_steps.find(|step| roadmap.step(step).is_some()).map(StepId::as_str);
        let new_kind = change.new_kind().filter(|kind| roadmap.kind(kind).is_some());
        if let Some(taken) = taken.or(new_kind.map(KindId::as_str)) {
            return Err(CoachRefusal::naming(RefusalCode::InvalidInput, taken));
        }

        // What reads as the name of a new one is that alone, whatever the roadmap holds under it.
        let is_known = |name: &str| !SentChange::names_a_new_one(name) || self.is_given(name);
        let shows = |step: &StepId| is_known(step.as_str()) && roadmap.has_step(step);
        if let Some(unknown) = steps.iter().find(|step| !shows(step)) {
            return Err(CoachRefusal::naming(
                RefusalCode::UnknownStep,
                unknown.as_str(),
            ));
        }
        let kinds = change.kinds_named();
        if kinds.is_empty() {
            return Ok(());
        }

        let legend = Legend::new(roadmap);
        let shown = legend.shown().into_iter().filter_map(LegendEntry::kind);
        let shown: BTreeSet<&KindId> = shown.collect();
        match kinds.iter().find(|kind| !is_known(kind.as_str()) || !shown.contains(**kind)) {
            Some(unknown) => Err(CoachRefusal::naming(
                RefusalCode::UnknownKind,
                unknown.as_str(),
            )),
            None => Ok(()),
        }
    }

    // A step whose delete can still be undone counts until it is gone.
    fn refuse_growth(&self, writes: &ChangeWrites, roadmap: &Roadmap) -> Result<(), CoachRefusal> {
        let growth = writes.growth(roadmap);
        let leaving = self.after.copy(self.tree).map_or(0, |copy| copy.leaving().len());
        let grown = [
            (
                Capacity::Steps,
                growth.steps,
                roadmap.present_steps() + leaving,
            ),
            (Capacity::Edges, growth.links, roadmap.present_edges()),
            (Capacity::Kinds, growth.kinds, roadmap.present_kinds().len()),
        ];

        let is_over = |(capacity, by, held): (Capacity, usize, usize)| {
            by > 0 && roadmap.refuse_growth(capacity, held + by).is_err()
        };
        match grown.into_iter().any(is_over) {
            true => Err(CoachRefusal::naming(
                RefusalCode::OverLimit,
                &self.tree.text(),
            )),
            false => Ok(()),
        }
    }

    // What the change goes by: that each step it names is there, and then what it writes. Of a new step or kind that is its coming alone, which nothing stood in place of.
    fn registers(
        &self,
        change: &Change,
        writes: &ChangeWrites,
        giving: &BTreeSet<String>,
    ) -> Vec<BaseRegister> {
        let named = change
            .steps_named()
            .into_iter()
            .map(|step| BaseRegister::step(step, StepRegister::Life));

        let mut registers: Vec<BaseRegister> = Vec::new();
        for register in named.chain(writes.registers()) {
            let owners = register.owners();
            let is_coming = register.is_life()
                && owners.len() == 1
                && owners.iter().any(|id| giving.contains(*id));
            let is_new = owners.iter().any(|id| giving.contains(*id) || self.is_given(id));
            if is_new && !is_coming {
                continue;
            }

            let stamp = self.book.stamp(&register);
            let register = register.with_stamp(stamp);
            if !registers.contains(&register) {
                registers.push(register);
            }
        }
        registers
    }

    // What else is wrong with the change, in the order it is told: the roadmap is not as the turn read it, a mark that cannot be, nothing to change, and words replaced unread.
    fn refusal(
        &self,
        change: &Change,
        writes: &ChangeWrites,
        registers: &[BaseRegister],
        roadmap: &Roadmap,
    ) -> Option<CoachRefusal> {
        let has_moved = |register: &&BaseRegister| {
            let seen = self.reads.as_ref().and_then(|(_, seen)| seen.stamp(register));
            seen.is_some_and(|seen| self.book.stamp(register) != Some(seen))
        };
        if let Some(moved) = registers.iter().find(has_moved) {
            let owner = moved.owners().last().copied().unwrap_or_default();
            return Some(CoachRefusal::naming(RefusalCode::RoadmapChanged, owner));
        }

        let refused = |code| Some(CoachRefusal::naming(code, change.subject()));
        if let Some(code) = writes.mark_refusal() {
            return refused(code);
        }
        if writes.is_unchanged(roadmap) {
            return refused(RefusalCode::NoChange);
        }

        let (reads, _) = self.reads.as_ref()?;
        let unread = writes.written().iter().find(|write| self.replaces_unread(reads, write));
        unread.and_then(|_| refused(RefusalCode::NotRead))
    }

    // The words of a step the changes themselves add are theirs to replace.
    fn replaces_unread(&self, reads: &TurnReads, write: &RecordChange) -> bool {
        let RecordChange::Step(write) = write else {
            return false;
        };
        let said = write.record();
        let Some(held) = self.before.step(said.id()).filter(|_| self.before.has_step(said.id()))
        else {
            return false;
        };

        let description = write.writes(StepRegister::Description).then_some(said.description());
        let links = write.writes(StepRegister::Links).then_some(said.links());
        reads.replaces_unread(self.tree, held, description, links)
    }
}
