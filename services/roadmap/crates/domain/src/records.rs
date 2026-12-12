use std::iter;

use crate::ids::{FracKey, KindId, StepId, TreeId};
use crate::time::{EpochMillis, Stamp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hue {
    Terracotta,
    Olive,
    Gold,
    Brick,
    Sky,
    Plum,
}

impl Hue {
    pub fn palette() -> Vec<Hue> {
        iter::successors(Some(Hue::Terracotta), |hue| hue.successor()).collect()
    }

    pub fn successor(self) -> Option<Hue> {
        match self {
            Hue::Terracotta => Some(Hue::Olive),
            Hue::Olive => Some(Hue::Gold),
            Hue::Gold => Some(Hue::Brick),
            Hue::Brick => Some(Hue::Sky),
            Hue::Sky => Some(Hue::Plum),
            Hue::Plum => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Hue::Terracotta => "terracotta",
            Hue::Olive => "olive",
            Hue::Gold => "gold",
            Hue::Brick => "brick",
            Hue::Sky => "sky",
            Hue::Plum => "plum",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Private,
    Public,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkStatus {
    Unmarked,
    Complete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parent {
    tree: TreeId,
    step: StepId,
}

impl Parent {
    pub fn new(tree: TreeId, step: StepId) -> Parent {
        Parent { tree, step }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    id: TreeId,
    parent: Option<Parent>,
    present: bool,
}

impl Tree {
    pub fn new(id: TreeId, parent: Option<Parent>) -> Tree {
        Tree {
            id,
            parent,
            present: true,
        }
    }

    pub fn with_present(self, present: bool) -> Tree {
        Tree { present, ..self }
    }

    pub fn id(&self) -> TreeId {
        self.id
    }

    pub fn parent(&self) -> Option<&Parent> {
        self.parent.as_ref()
    }

    pub fn present(&self) -> bool {
        self.present
    }

    pub fn sits_at(&self, tree: TreeId, step: &StepId) -> bool {
        self.parent.as_ref().is_some_and(|parent| parent.tree() == tree && parent.step() == step)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    title: String,
    guide: String,
    guide_inherited: bool,
    visibility: Visibility,
    reach: Visibility,
}

impl Meta {
    pub fn new(title: String) -> Meta {
        Meta {
            title,
            guide: String::new(),
            guide_inherited: false,
            visibility: Visibility::Private,
            reach: Visibility::Private,
        }
    }

    pub fn with_guide(self, guide: String, guide_inherited: bool) -> Meta {
        Meta {
            guide,
            guide_inherited,
            ..self
        }
    }

    pub fn with_visibility(self, visibility: Visibility) -> Meta {
        Meta { visibility, ..self }
    }

    pub fn with_reach(self, reach: Visibility) -> Meta {
        Meta { reach, ..self }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn guide(&self) -> &str {
        &self.guide
    }

    pub fn guide_inherited(&self) -> bool {
        self.guide_inherited
    }

    pub fn visibility(&self) -> Visibility {
        self.visibility
    }

    pub fn reach(&self) -> Visibility {
        self.reach
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    tree: TreeId,
    set_at: Stamp,
}

impl Branch {
    pub fn new(tree: TreeId, set_at: Stamp) -> Branch {
        Branch { tree, set_at }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn set_at(&self) -> &Stamp {
        &self.set_at
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    id: StepId,
    present: bool,
    born: Stamp,
    ord: FracKey,
    label: String,
    icon: String,
    color: Hue,
    description: String,
    branch: Option<Branch>,
}

impl Step {
    pub fn new(id: StepId, born: Stamp, ord: FracKey) -> Step {
        Step {
            id,
            present: true,
            born,
            ord,
            label: String::new(),
            icon: String::new(),
            color: Hue::Terracotta,
            description: String::new(),
            branch: None,
        }
    }

    pub fn with_present(self, present: bool) -> Step {
        Step { present, ..self }
    }

    pub fn with_label(self, label: String) -> Step {
        Step { label, ..self }
    }

    pub fn with_icon(self, icon: String) -> Step {
        Step { icon, ..self }
    }

    pub fn with_color(self, color: Hue) -> Step {
        Step { color, ..self }
    }

    pub fn with_description(self, description: String) -> Step {
        Step {
            description,
            ..self
        }
    }

    pub fn with_branch(self, branch: Branch) -> Step {
        Step {
            branch: Some(branch),
            ..self
        }
    }

    pub fn id(&self) -> &StepId {
        &self.id
    }

    pub fn present(&self) -> bool {
        self.present
    }

    pub fn born(&self) -> &Stamp {
        &self.born
    }

    pub fn ord(&self) -> &FracKey {
        &self.ord
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn icon(&self) -> &str {
        &self.icon
    }

    pub fn color(&self) -> Hue {
        self.color
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn branch(&self) -> Option<&Branch> {
        self.branch.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    from: StepId,
    to: StepId,
    present: bool,
}

impl Edge {
    pub fn new(from: StepId, to: StepId) -> Edge {
        Edge {
            from,
            to,
            present: true,
        }
    }

    pub fn with_present(self, present: bool) -> Edge {
        Edge { present, ..self }
    }

    pub fn from(&self) -> &StepId {
        &self.from
    }

    pub fn to(&self) -> &StepId {
        &self.to
    }

    pub fn present(&self) -> bool {
        self.present
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kind {
    id: KindId,
    present: bool,
    born: Stamp,
    ord: FracKey,
    hue: Hue,
    label: String,
}

impl Kind {
    pub fn new(id: KindId, born: Stamp, ord: FracKey) -> Kind {
        Kind {
            id,
            present: true,
            born,
            ord,
            hue: Hue::Terracotta,
            label: String::new(),
        }
    }

    pub fn with_present(self, present: bool) -> Kind {
        Kind { present, ..self }
    }

    pub fn with_hue(self, hue: Hue) -> Kind {
        Kind { hue, ..self }
    }

    pub fn with_label(self, label: String) -> Kind {
        Kind { label, ..self }
    }

    pub fn id(&self) -> &KindId {
        &self.id
    }

    pub fn present(&self) -> bool {
        self.present
    }

    pub fn born(&self) -> &Stamp {
        &self.born
    }

    pub fn ord(&self) -> &FracKey {
        &self.ord
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn label(&self) -> &str {
        &self.label
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    step: StepId,
    status: MarkStatus,
    stamp: Stamp,
    recorded_at: Option<EpochMillis>,
    device_at: Option<EpochMillis>,
}

impl Mark {
    pub fn new(step: StepId, status: MarkStatus, stamp: Stamp) -> Mark {
        Mark {
            step,
            status,
            stamp,
            recorded_at: None,
            device_at: None,
        }
    }

    pub fn with_recorded_at(self, recorded_at: EpochMillis) -> Mark {
        Mark {
            recorded_at: Some(recorded_at),
            ..self
        }
    }

    pub fn with_device_at(self, device_at: EpochMillis) -> Mark {
        Mark {
            device_at: Some(device_at),
            ..self
        }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn status(&self) -> MarkStatus {
        self.status
    }

    pub fn is_complete(&self) -> bool {
        self.status == MarkStatus::Complete
    }

    pub fn stamp(&self) -> &Stamp {
        &self.stamp
    }

    pub fn recorded_at(&self) -> Option<EpochMillis> {
        self.recorded_at
    }

    pub fn device_at(&self) -> Option<EpochMillis> {
        self.device_at
    }

    pub fn at(&self) -> Option<EpochMillis> {
        match self.device_at {
            Some(device_at) if device_at.millis() > 0 => Some(device_at),
            Some(_) | None => self.recorded_at,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pointer {
    step: StepId,
    present: bool,
    opens: TreeId,
    set_at: Stamp,
}

impl Pointer {
    pub fn new(step: StepId, opens: TreeId, set_at: Stamp) -> Pointer {
        Pointer {
            step,
            present: true,
            opens,
            set_at,
        }
    }

    pub fn with_present(self, present: bool) -> Pointer {
        Pointer { present, ..self }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn present(&self) -> bool {
        self.present
    }

    pub fn opens(&self) -> TreeId {
        self.opens
    }

    pub fn set_at(&self) -> &Stamp {
        &self.set_at
    }
}
