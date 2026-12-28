use product_roadmap::ids::{KindId, StepId};
use product_roadmap::records::{Hue, MarkStatus};

use crate::coach::proposals::change::Change;
use crate::coach::proposals::sent_change::ChangeOp;

// The step or the kind that a change is read under: the one that waits for a link, and the one that stays of two that fold into one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Touched {
    Step(StepId),
    Kind(KindId),
}

impl Touched {
    pub fn new(change: &Change) -> Touched {
        match change {
            Change::AddStep { step, .. } => Touched::Step(step.id().clone()),
            Change::Connect(link) | Change::Disconnect(link) => Touched::Step(link.to().clone()),
            Change::RemoveStep(step)
            | Change::Rename { step, .. }
            | Change::Describe { step, .. }
            | Change::SetKind { step, .. }
            | Change::Merge { kept: step, .. }
            | Change::Split { step, .. }
            | Change::SetProgress { step, .. } => Touched::Step(step.clone()),
            Change::AddKind { kind, .. }
            | Change::RenameKind { kind, .. }
            | Change::RecolorKind { kind, .. } => Touched::Kind(kind.clone()),
        }
    }

    pub fn step(&self) -> Option<&StepId> {
        match self {
            Touched::Step(step) => Some(step),
            Touched::Kind(_) => None,
        }
    }

    pub fn kind(&self) -> Option<&KindId> {
        match self {
            Touched::Kind(kind) => Some(kind),
            Touched::Step(_) => None,
        }
    }
}

// A step that a row names beside its own.
#[derive(Clone, PartialEq)]
pub struct NamedStep {
    id: StepId,
    label: String,
    is_added: bool,
}

impl NamedStep {
    pub fn new(id: StepId, label: String) -> NamedStep {
        NamedStep {
            id,
            label,
            is_added: false,
        }
    }

    // One that the changes add.
    pub fn added(self, is_added: bool) -> NamedStep {
        NamedStep { is_added, ..self }
    }

    pub fn id(&self) -> &StepId {
        &self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn is_added(&self) -> bool {
        self.is_added
    }
}

// A step that followed one that goes, and what it follows then.
#[derive(Clone, PartialEq)]
pub struct Follower {
    step: NamedStep,
    follows: Vec<NamedStep>,
}

impl Follower {
    pub fn new(step: NamedStep, follows: Vec<NamedStep>) -> Follower {
        Follower { step, follows }
    }

    pub fn step(&self) -> &NamedStep {
        &self.step
    }

    pub fn follows(&self) -> &[NamedStep] {
        &self.follows
    }
}

// What it costs that a step goes: its done mark, and what followed it.
#[derive(Clone, PartialEq)]
pub struct RemovalCost {
    is_done: bool,
    followers: Vec<Follower>,
}

impl RemovalCost {
    pub fn new(is_done: bool, followers: Vec<Follower>) -> RemovalCost {
        RemovalCost { is_done, followers }
    }

    pub fn is_done(&self) -> bool {
        self.is_done
    }

    pub fn followers(&self) -> &[Follower] {
        &self.followers
    }
}

// One thing that a set of changes does to the step or the kind of a row.
pub enum RowEffect {
    Adds,
    Removes,
    // Each with what stood before the first change of it. None where the roadmap holds none.
    Renames { from: Option<String> },
    Describes { from: String, to: String },
    ChangesLinks,
    Wears { kind: KindId, label: String },
    Requires(Vec<NamedStep>),
    Drops(NamedStep),
    Marks(MarkStatus),
    TakesIn(NamedStep),
    SplitsInto(Vec<NamedStep>),
    Recolors { from: Option<Hue>, to: Hue },
    Costs(RemovalCost),
}

// All that a set does to one step or one kind, which is what a person counts as a change.
#[derive(Clone, PartialEq)]
pub struct ReviewRow {
    touched: Touched,
    label: String,
    ops: Vec<ChangeOp>,
    is_added: bool,
    is_removed: bool,
    renamed: Option<String>,
    described: Option<(String, String)>,
    has_new_links: bool,
    kind: Option<(KindId, String)>,
    requires: Vec<NamedStep>,
    drops: Vec<NamedStep>,
    status: Option<MarkStatus>,
    merged: Vec<NamedStep>,
    parts: Vec<NamedStep>,
    hue: Option<(Option<Hue>, Hue)>,
    cost: Option<RemovalCost>,
    unlocks: Option<usize>,
}

impl ReviewRow {
    pub fn new(touched: Touched, label: String) -> ReviewRow {
        ReviewRow {
            touched,
            label,
            ops: Vec::new(),
            is_added: false,
            is_removed: false,
            renamed: None,
            described: None,
            has_new_links: false,
            kind: None,
            requires: Vec::new(),
            drops: Vec::new(),
            status: None,
            merged: Vec::new(),
            parts: Vec::new(),
            hue: None,
            cost: None,
            unlocks: None,
        }
    }

    pub fn with_op(mut self, op: ChangeOp) -> ReviewRow {
        if !self.ops.contains(&op) {
            self.ops.push(op);
        }
        self
    }

    pub fn with(mut self, effect: RowEffect) -> ReviewRow {
        match effect {
            RowEffect::Adds => self.is_added = true,
            RowEffect::Removes => self.is_removed = true,
            RowEffect::Renames { from } => self.renamed = self.renamed.or(from),
            RowEffect::Describes { from, to } => self.described = Some((from, to)),
            RowEffect::ChangesLinks => self.has_new_links = true,
            RowEffect::Wears { kind, label } => self.kind = Some((kind, label)),
            RowEffect::Requires(steps) => self.requires.extend(steps),
            RowEffect::Drops(step) => self.drops.push(step),
            RowEffect::Marks(status) => self.status = Some(status),
            RowEffect::TakesIn(step) => self.merged.push(step),
            RowEffect::SplitsInto(parts) => self.parts = parts,
            RowEffect::Recolors { from, to } => {
                let first = self.hue.and_then(|(from, _)| from);
                self.hue = Some((first.or(from), to));
            }
            RowEffect::Costs(cost) => self.cost = Some(cost),
        }
        self
    }

    pub fn with_unlocks(self, unlocks: usize) -> ReviewRow {
        ReviewRow {
            unlocks: Some(unlocks),
            ..self
        }
    }

    pub fn touched(&self) -> &Touched {
        &self.touched
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn ops(&self) -> &[ChangeOp] {
        &self.ops
    }

    pub fn is_added(&self) -> bool {
        self.is_added
    }

    pub fn is_removed(&self) -> bool {
        self.is_removed
    }

    // The name before.
    pub fn renamed(&self) -> Option<&str> {
        self.renamed.as_deref()
    }

    // The description before, and after.
    pub fn described(&self) -> Option<(&str, &str)> {
        self.described.as_ref().map(|(from, to)| (from.as_str(), to.as_str()))
    }

    pub fn has_new_links(&self) -> bool {
        self.has_new_links
    }

    // The kind a step comes to be of, and what that is called.
    pub fn kind(&self) -> Option<(&KindId, &str)> {
        self.kind.as_ref().map(|(kind, label)| (kind, label.as_str()))
    }

    pub fn requires(&self) -> &[NamedStep] {
        &self.requires
    }

    pub fn drops(&self) -> &[NamedStep] {
        &self.drops
    }

    pub fn status(&self) -> Option<MarkStatus> {
        self.status
    }

    pub fn merged(&self) -> &[NamedStep] {
        &self.merged
    }

    pub fn parts(&self) -> &[NamedStep] {
        &self.parts
    }

    // A kind's hue before, where it had one, and after.
    pub fn hue(&self) -> Option<(Option<Hue>, Hue)> {
        self.hue
    }

    pub fn cost(&self) -> Option<&RemovalCost> {
        self.cost.as_ref()
    }

    // Of a step that follows another no more: how many open once it is done.
    pub fn unlocks(&self) -> Option<usize> {
        self.unlocks
    }
}
