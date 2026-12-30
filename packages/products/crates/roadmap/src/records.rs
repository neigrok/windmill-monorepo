use std::iter;

use crate::ids::{FolderId, FracKey, KindId, StepId, StepLinkId, SubtaskId, TreeId};
use crate::time::{EpochMillis, RecordStamp, Stamp};

pub trait Life {
    fn present(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Touched<R> {
    before: Option<R>,
    after: Option<R>,
}

pub enum LifeChange<'a, R> {
    Came(&'a R),
    Went(&'a R),
    Stayed { before: &'a R, after: &'a R },
    Absent,
}

impl<R> Touched<R> {
    pub fn new(before: Option<R>, after: Option<R>) -> Touched<R> {
        Touched { before, after }
    }

    pub fn before(&self) -> Option<&R> {
        self.before.as_ref()
    }

    pub fn after(&self) -> Option<&R> {
        self.after.as_ref()
    }
}

impl<R: Life> Touched<R> {
    pub fn life_change(&self) -> LifeChange<'_, R> {
        let before = self.before.as_ref().filter(|record| record.present());
        let after = self.after.as_ref().filter(|record| record.present());

        match (before, after) {
            (None, Some(after)) => LifeChange::Came(after),
            (Some(before), None) => LifeChange::Went(before),
            (Some(before), Some(after)) => LifeChange::Stayed { before, after },
            (None, None) => LifeChange::Absent,
        }
    }
}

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
    pub const UNNAMED: Hue = Hue::Terracotta;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Visibility {
    Private,
    Public,
}

impl Visibility {
    pub fn name(self) -> &'static str {
        match self {
            Visibility::Private => "private",
            Visibility::Public => "public",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarkStatus {
    Unmarked,
    Complete,
}

impl MarkStatus {
    pub fn name(self) -> &'static str {
        match self {
            MarkStatus::Unmarked => "none",
            MarkStatus::Complete => "complete",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
    born: RecordStamp,
    parent: Option<Parent>,
    present: bool,
    folder: Option<FolderId>,
}

impl Tree {
    // A tree to be born; one read from its row carries the born it was stamped with.
    pub fn new(id: TreeId, parent: Option<Parent>) -> Tree {
        Tree {
            id,
            born: RecordStamp::Unstamped,
            parent,
            present: true,
            folder: None,
        }
    }

    pub fn with_born(self, born: RecordStamp) -> Tree {
        Tree { born, ..self }
    }

    pub fn with_present(self, present: bool) -> Tree {
        Tree { present, ..self }
    }

    pub fn with_parent(self, parent: Option<Parent>) -> Tree {
        Tree { parent, ..self }
    }

    pub fn with_folder(self, folder: Option<FolderId>) -> Tree {
        Tree { folder, ..self }
    }

    pub fn id(&self) -> TreeId {
        self.id
    }

    pub fn born(&self) -> &RecordStamp {
        &self.born
    }

    pub fn parent(&self) -> Option<&Parent> {
        self.parent.as_ref()
    }

    pub fn folder(&self) -> Option<FolderId> {
        self.folder
    }

    pub fn sits_at(&self, tree: TreeId, step: &StepId) -> bool {
        self.parent.as_ref().is_some_and(|parent| parent.tree() == tree && parent.step() == step)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    title: String,
    guide: String,
    guide_set_at: Option<Stamp>,
    guide_inherited: bool,
    visibility: Visibility,
    reach: Visibility,
    root: Option<TreeId>,
    parent: Option<Parent>,
    depth: usize,
    forked_from: Option<TreeId>,
}

impl Meta {
    pub fn new(title: String) -> Meta {
        Meta {
            title,
            guide: String::new(),
            guide_set_at: None,
            guide_inherited: false,
            visibility: Visibility::Private,
            reach: Visibility::Private,
            root: None,
            parent: None,
            depth: 0,
            forked_from: None,
        }
    }

    pub fn with_title(self, title: String) -> Meta {
        Meta { title, ..self }
    }

    pub fn with_guide(self, guide: String) -> Meta {
        Meta { guide, ..self }
    }

    pub fn with_guide_set_at(self, guide_set_at: Option<Stamp>) -> Meta {
        Meta {
            guide_set_at,
            ..self
        }
    }

    pub fn with_guide_inherited(self, guide_inherited: bool) -> Meta {
        Meta {
            guide_inherited,
            ..self
        }
    }

    pub fn with_guide_owned(self) -> Meta {
        self.with_guide_inherited(false)
    }

    pub fn with_visibility(self, visibility: Visibility) -> Meta {
        Meta { visibility, ..self }
    }

    pub fn with_reach(self, reach: Visibility) -> Meta {
        Meta { reach, ..self }
    }

    pub fn with_root(self, root: Option<TreeId>) -> Meta {
        Meta { root, ..self }
    }

    pub fn with_parent(self, parent: Option<Parent>) -> Meta {
        Meta { parent, ..self }
    }

    pub fn with_depth(self, depth: usize) -> Meta {
        Meta { depth, ..self }
    }

    pub fn with_forked_from(self, forked_from: Option<TreeId>) -> Meta {
        Meta {
            forked_from,
            ..self
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn guide(&self) -> &str {
        &self.guide
    }

    pub fn guide_set_at(&self) -> Option<&Stamp> {
        self.guide_set_at.as_ref()
    }

    pub fn guide_inherited(&self) -> bool {
        self.guide_inherited
    }

    pub fn guide_written_since(&self, stored: Option<&Meta>) -> bool {
        let Some(stored) = stored else {
            return self.guide_set_at.is_some();
        };

        stored.guide != self.guide || stored.guide_set_at != self.guide_set_at
    }

    pub fn visibility(&self) -> Visibility {
        self.visibility
    }

    pub fn reach(&self) -> Visibility {
        self.reach
    }

    pub fn root(&self) -> Option<TreeId> {
        self.root
    }

    pub fn parent(&self) -> Option<&Parent> {
        self.parent.as_ref()
    }

    pub fn depth(&self) -> usize {
        self.depth
    }

    pub fn forked_from(&self) -> Option<TreeId> {
        self.forked_from
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    tree: TreeId,
    set_at: RecordStamp,
}

impl Branch {
    pub fn new(tree: TreeId, set_at: RecordStamp) -> Branch {
        Branch { tree, set_at }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn set_at(&self) -> &RecordStamp {
        &self.set_at
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    url: String,
    label: String,
}

impl Link {
    pub fn new(url: String, label: String) -> Link {
        Link { url, label }
    }

    pub fn with_url(self, url: String) -> Link {
        Link { url, ..self }
    }

    pub fn with_label(self, label: String) -> Link {
        Link { label, ..self }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn label(&self) -> &str {
        &self.label
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AuthoredOrder<'a, I: Ord> {
    ord: &'a str,
    born: &'a RecordStamp,
    id: &'a I,
}

impl<'a, I: Ord> AuthoredOrder<'a, I> {
    // An absent order key sorts first, as the empty key, then birth and id decide, as the web's `authoredOrder` does.
    pub fn new(ord: Option<&'a FracKey>, born: &'a RecordStamp, id: &'a I) -> AuthoredOrder<'a, I> {
        AuthoredOrder {
            ord: ord.map_or("", FracKey::as_str),
            born,
            id,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    id: StepId,
    present: bool,
    born: RecordStamp,
    ord: Option<FracKey>,
    label: String,
    icon: String,
    color: Option<Hue>,
    status: Option<MarkStatus>,
    description: String,
    links: Vec<Link>,
    branch: Option<Branch>,
    recorded_at: Option<EpochMillis>,
}

impl Step {
    pub fn new(id: StepId, born: RecordStamp) -> Step {
        Step {
            id,
            present: true,
            born,
            ord: None,
            label: String::new(),
            icon: String::new(),
            color: None,
            status: None,
            description: String::new(),
            links: Vec::new(),
            branch: None,
            recorded_at: None,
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
        Step {
            color: Some(color),
            ..self
        }
    }

    pub fn with_description(self, description: String) -> Step {
        Step {
            description,
            ..self
        }
    }

    pub fn with_ord(self, ord: FracKey) -> Step {
        Step {
            ord: Some(ord),
            ..self
        }
    }

    pub fn with_status(self, status: Option<MarkStatus>) -> Step {
        Step { status, ..self }
    }

    pub fn with_links(self, links: Vec<Link>) -> Step {
        Step { links, ..self }
    }

    pub fn with_branch(self, branch: Option<Branch>) -> Step {
        Step { branch, ..self }
    }

    pub fn with_recorded_at(self, recorded_at: EpochMillis) -> Step {
        Step {
            recorded_at: Some(recorded_at),
            ..self
        }
    }

    pub fn id(&self) -> &StepId {
        &self.id
    }

    pub fn authored_order(&self) -> AuthoredOrder<'_, StepId> {
        AuthoredOrder::new(self.ord.as_ref(), &self.born, &self.id)
    }

    pub fn born(&self) -> &RecordStamp {
        &self.born
    }

    pub fn ord(&self) -> Option<&FracKey> {
        self.ord.as_ref()
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn icon(&self) -> &str {
        &self.icon
    }

    pub fn color(&self) -> Hue {
        self.color.unwrap_or(Hue::UNNAMED)
    }

    pub fn written_color(&self) -> Option<Hue> {
        self.color
    }

    pub fn status(&self) -> Option<MarkStatus> {
        self.status
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn links(&self) -> &[Link] {
        &self.links
    }

    pub fn branch(&self) -> Option<&Branch> {
        self.branch.as_ref()
    }

    pub fn recorded_at(&self) -> Option<EpochMillis> {
        self.recorded_at
    }

    // When the person made the step: its birth's time, else the server's receipt where the birth holds no time.
    pub fn created_at(&self) -> Option<EpochMillis> {
        match self.born.minted() {
            Some(born) if born.ms() > 0 => Some(born.epoch_millis()),
            Some(_) | None => self.recorded_at,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeKey {
    from: StepId,
    to: StepId,
}

impl EdgeKey {
    pub fn new(from: StepId, to: StepId) -> EdgeKey {
        EdgeKey { from, to }
    }

    pub fn from(&self) -> &StepId {
        &self.from
    }

    pub fn to(&self) -> &StepId {
        &self.to
    }

    pub fn edge(&self) -> Edge {
        Edge::new(self.from.clone(), self.to.clone())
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

    pub fn key(&self) -> EdgeKey {
        EdgeKey::new(self.from.clone(), self.to.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Kind {
    id: KindId,
    present: bool,
    born: RecordStamp,
    ord: Option<FracKey>,
    hue: Hue,
    label: String,
    description: String,
}

impl Kind {
    pub fn new(id: KindId, born: RecordStamp) -> Kind {
        Kind {
            id,
            present: true,
            born,
            ord: None,
            hue: Hue::Terracotta,
            label: String::new(),
            description: String::new(),
        }
    }

    pub fn with_present(self, present: bool) -> Kind {
        Kind { present, ..self }
    }

    pub fn with_ord(self, ord: FracKey) -> Kind {
        Kind {
            ord: Some(ord),
            ..self
        }
    }

    pub fn with_hue(self, hue: Hue) -> Kind {
        Kind { hue, ..self }
    }

    pub fn with_label(self, label: String) -> Kind {
        Kind { label, ..self }
    }

    pub fn with_description(self, description: String) -> Kind {
        Kind {
            description,
            ..self
        }
    }

    pub fn id(&self) -> &KindId {
        &self.id
    }

    pub fn authored_order(&self) -> AuthoredOrder<'_, KindId> {
        AuthoredOrder::new(self.ord.as_ref(), &self.born, &self.id)
    }

    pub fn born(&self) -> &RecordStamp {
        &self.born
    }

    pub fn ord(&self) -> Option<&FracKey> {
        self.ord.as_ref()
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn description(&self) -> &str {
        &self.description
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    step: StepId,
    status: MarkStatus,
    out_of_order: bool,
    stamp: RecordStamp,
    recorded_at: Option<EpochMillis>,
    device_at: Option<EpochMillis>,
}

impl Mark {
    pub fn new(step: StepId, status: MarkStatus, stamp: RecordStamp) -> Mark {
        Mark {
            step,
            status,
            out_of_order: false,
            stamp,
            recorded_at: None,
            device_at: None,
        }
    }

    pub fn with_status(self, status: MarkStatus) -> Mark {
        Mark { status, ..self }
    }

    pub fn with_out_of_order(self, out_of_order: bool) -> Mark {
        Mark {
            out_of_order,
            ..self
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

    pub fn out_of_order(&self) -> bool {
        self.out_of_order
    }

    pub fn is_complete(&self) -> bool {
        self.status == MarkStatus::Complete
    }

    pub fn stamp(&self) -> &RecordStamp {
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
    set_at: RecordStamp,
}

impl Pointer {
    pub fn new(step: StepId, opens: TreeId, set_at: RecordStamp) -> Pointer {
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

    pub fn with_opens(self, opens: TreeId) -> Pointer {
        Pointer { opens, ..self }
    }

    pub fn with_set_at(self, set_at: RecordStamp) -> Pointer {
        Pointer { set_at, ..self }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn opens(&self) -> TreeId {
        self.opens
    }

    pub fn set_at(&self) -> &RecordStamp {
        &self.set_at
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtask {
    id: SubtaskId,
    present: bool,
    step: StepId,
    label: String,
    done: bool,
    ord: Option<FracKey>,
}

impl Subtask {
    pub fn new(id: SubtaskId, step: StepId) -> Subtask {
        Subtask {
            id,
            present: true,
            step,
            label: String::new(),
            done: false,
            ord: None,
        }
    }

    pub fn with_present(self, present: bool) -> Subtask {
        Subtask { present, ..self }
    }

    pub fn with_label(self, label: String) -> Subtask {
        Subtask { label, ..self }
    }

    pub fn with_done(self, done: bool) -> Subtask {
        Subtask { done, ..self }
    }

    pub fn with_ord(self, ord: FracKey) -> Subtask {
        Subtask {
            ord: Some(ord),
            ..self
        }
    }

    pub fn id(&self) -> &SubtaskId {
        &self.id
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn done(&self) -> bool {
        self.done
    }

    pub fn ord(&self) -> Option<&FracKey> {
        self.ord.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepLink {
    id: StepLinkId,
    present: bool,
    step: StepId,
    url: Option<String>,
    title: String,
    ord: Option<FracKey>,
}

impl StepLink {
    pub fn new(id: StepLinkId, step: StepId) -> StepLink {
        StepLink {
            id,
            present: true,
            step,
            url: None,
            title: String::new(),
            ord: None,
        }
    }

    pub fn with_present(self, present: bool) -> StepLink {
        StepLink { present, ..self }
    }

    pub fn with_url(self, url: Option<String>) -> StepLink {
        StepLink { url, ..self }
    }

    pub fn with_title(self, title: String) -> StepLink {
        StepLink { title, ..self }
    }

    pub fn with_ord(self, ord: FracKey) -> StepLink {
        StepLink {
            ord: Some(ord),
            ..self
        }
    }

    pub fn id(&self) -> &StepLinkId {
        &self.id
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn ord(&self) -> Option<&FracKey> {
        self.ord.as_ref()
    }
}

// A step's note: merged text, keyed by the step it annotates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepNote {
    step: StepId,
    text: String,
}

impl StepNote {
    pub fn new(step: StepId, text: String) -> StepNote {
        StepNote { step, text }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

impl Life for Subtask {
    fn present(&self) -> bool {
        self.present
    }
}

impl Life for StepLink {
    fn present(&self) -> bool {
        self.present
    }
}

impl Life for Tree {
    fn present(&self) -> bool {
        self.present
    }
}

impl Life for Step {
    fn present(&self) -> bool {
        self.present
    }
}

impl Life for Edge {
    fn present(&self) -> bool {
        self.present
    }
}

impl Life for Kind {
    fn present(&self) -> bool {
        self.present
    }
}

impl Life for Pointer {
    fn present(&self) -> bool {
        self.present
    }
}

#[cfg(test)]
mod tests {
    use crate::time::Stamp;

    use super::*;

    #[test]
    fn a_step_with_no_order_key_sorts_first_and_ties_fall_to_birth_then_id() {
        let step = |id: &str, born: u64| {
            let born = RecordStamp::Minted(Stamp::new(born, 0, "r_aaaaaaaaaaaa"));
            Step::new(StepId::new(id).unwrap(), born)
        };
        let mut steps = [
            step("Big task", 1000).with_ord(FracKey::new("a0")),
            step("Late task", 2000),
            step("Early task", 1000),
            step("Same time", 1000),
            step("Empty key", 3000).with_ord(FracKey::new("")),
        ];

        steps.sort_by(|first, second| first.authored_order().cmp(&second.authored_order()));

        let ids: Vec<&str> = steps.iter().map(|step| step.id().as_str()).collect();
        assert_eq!(
            ids,
            [
                "Early task",
                "Same time",
                "Late task",
                "Empty key",
                "Big task"
            ]
        );
    }

    #[test]
    fn a_step_born_at_no_time_was_made_when_the_server_received_it() {
        let step = |born: RecordStamp| Step::new(StepId::new("step").unwrap(), born);
        let received = EpochMillis::new(3000);

        let born = step(RecordStamp::Minted(Stamp::new(1000, 0, "phone")));
        let born_at_no_time = step(RecordStamp::Minted(Stamp::new(0, 1, "phone")));
        let unstamped = step(RecordStamp::Unstamped);

        assert_eq!(unstamped.created_at(), None);
        assert_eq!(
            [born, born_at_no_time, unstamped]
                .map(|step| step.with_recorded_at(received).created_at().map(EpochMillis::millis)),
            [Some(1000), Some(3000), Some(3000)]
        );
    }
}
