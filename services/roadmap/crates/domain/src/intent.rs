use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::ids::{FolderId, KindId, StepId, TreeId};
use crate::records::{Edge, EdgeKey, Kind, Life, Mark, Pointer, Step, Touched};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Replica,
    Server,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeWrite {
    Death,
    Folder(Option<FolderId>),
}

impl TreeWrite {
    pub fn files(self) -> bool {
        match self {
            TreeWrite::Folder(Some(_)) => true,
            TreeWrite::Folder(None) | TreeWrite::Death => false,
        }
    }
}

pub trait Record: Clone {
    type Key: Clone + Ord + fmt::Debug;
    type Register: Copy + Ord + fmt::Debug;

    const LIFE: Option<Self::Register>;

    fn key(&self) -> Self::Key;

    fn with_register(self, register: Self::Register, written: &Self) -> Self;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrittenLife {
    Alive,
    Dead,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write<R: Record> {
    record: R,
    registers: BTreeSet<R::Register>,
}

impl<R: Record> Write<R> {
    pub fn new(record: R, registers: &[R::Register]) -> Write<R> {
        Write {
            record,
            registers: registers.iter().copied().collect(),
        }
    }

    pub fn record(&self) -> &R {
        &self.record
    }

    pub fn registers(&self) -> &BTreeSet<R::Register> {
        &self.registers
    }

    pub fn writes(&self, register: R::Register) -> bool {
        self.registers.contains(&register)
    }

    pub fn merge(self, later: Write<R>) -> Write<R> {
        let record = later.registers.iter().fold(self.record, |record, &register| {
            record.with_register(register, &later.record)
        });
        let registers = &self.registers | &later.registers;

        Write { record, registers }
    }

    pub fn onto(&self, held: Option<&R>) -> R {
        let Some(held) = held else {
            return self.record.clone();
        };

        self.registers.iter().fold(held.clone(), |record, &register| {
            record.with_register(register, &self.record)
        })
    }

    pub fn touched(&self, held: Option<&R>) -> Touched<R> {
        Touched::new(held.cloned(), Some(self.onto(held)))
    }
}

impl<R: Record + Life> Write<R> {
    pub fn life(&self) -> Option<WrittenLife> {
        let life = R::LIFE?;
        if !self.writes(life) {
            return None;
        }

        if self.record.present() {
            return Some(WrittenLife::Alive);
        }

        Some(WrittenLife::Dead)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordWrites<R: Record> {
    writes: BTreeMap<R::Key, Write<R>>,
}

impl<R: Record> RecordWrites<R> {
    pub fn add(&mut self, write: Write<R>) {
        match self.writes.entry(write.record().key()) {
            Entry::Vacant(vacant) => {
                vacant.insert(write);
            }
            Entry::Occupied(occupied) => {
                let (key, earlier) = occupied.remove_entry();
                self.writes.insert(key, earlier.merge(write));
            }
        }
    }

    pub fn merge(mut self, later: RecordWrites<R>) -> RecordWrites<R> {
        for write in later.writes.into_values() {
            self.add(write);
        }

        self
    }

    pub fn get(&self, key: &R::Key) -> Option<&Write<R>> {
        self.writes.get(key)
    }

    pub fn writes(&self) -> Vec<&Write<R>> {
        self.writes.values().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.writes.is_empty()
    }
}

impl<R: Record> Default for RecordWrites<R> {
    fn default() -> RecordWrites<R> {
        RecordWrites {
            writes: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoadmapWrites {
    steps: RecordWrites<Step>,
    edges: RecordWrites<Edge>,
    kinds: RecordWrites<Kind>,
}

impl RoadmapWrites {
    pub fn add_step(&mut self, write: Write<Step>) {
        self.steps.add(write);
    }

    pub fn add_edge(&mut self, write: Write<Edge>) {
        self.edges.add(write);
    }

    pub fn add_kind(&mut self, write: Write<Kind>) {
        self.kinds.add(write);
    }

    pub fn merge(self, later: RoadmapWrites) -> RoadmapWrites {
        RoadmapWrites {
            steps: self.steps.merge(later.steps),
            edges: self.edges.merge(later.edges),
            kinds: self.kinds.merge(later.kinds),
        }
    }

    pub fn steps(&self) -> &RecordWrites<Step> {
        &self.steps
    }

    pub fn edges(&self) -> &RecordWrites<Edge> {
        &self.edges
    }

    pub fn kinds(&self) -> &RecordWrites<Kind> {
        &self.kinds
    }

    pub fn touches_openings(&self) -> bool {
        self.steps.writes().iter().any(|write| {
            let registers = write.registers();
            registers.contains(&StepRegister::Life) || registers.contains(&StepRegister::Branch)
        })
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.edges.is_empty() && self.kinds.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayWrites {
    marks: RecordWrites<Mark>,
    pointers: RecordWrites<Pointer>,
}

impl OverlayWrites {
    pub fn add_mark(&mut self, write: Write<Mark>) {
        self.marks.add(write);
    }

    pub fn add_pointer(&mut self, write: Write<Pointer>) {
        self.pointers.add(write);
    }

    pub fn merge(self, later: OverlayWrites) -> OverlayWrites {
        OverlayWrites {
            marks: self.marks.merge(later.marks),
            pointers: self.pointers.merge(later.pointers),
        }
    }

    pub fn marks(&self) -> &RecordWrites<Mark> {
        &self.marks
    }

    pub fn pointers(&self) -> &RecordWrites<Pointer> {
        &self.pointers
    }

    pub fn sets_pointers(&self) -> bool {
        self.pointers.writes().iter().any(|write| write.life() == Some(WrittenLife::Alive))
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty() && self.pointers.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writes {
    roadmaps: BTreeMap<TreeId, RoadmapWrites>,
    overlays: BTreeMap<TreeId, OverlayWrites>,
}

impl Writes {
    pub fn new(tree: TreeId, roadmap: RoadmapWrites, overlay: OverlayWrites) -> Writes {
        let mut writes = Writes::default();
        if !roadmap.is_empty() {
            writes.roadmaps.insert(tree, roadmap);
        }
        if !overlay.is_empty() {
            writes.overlays.insert(tree, overlay);
        }

        writes
    }

    pub fn merge(mut self, later: Writes) -> Writes {
        for (tree, roadmap) in later.roadmaps {
            let earlier = self.roadmaps.remove(&tree).unwrap_or_default();
            self.roadmaps.insert(tree, earlier.merge(roadmap));
        }
        for (tree, overlay) in later.overlays {
            let earlier = self.overlays.remove(&tree).unwrap_or_default();
            self.overlays.insert(tree, earlier.merge(overlay));
        }

        self
    }

    pub fn roadmap(&self, tree: TreeId) -> Option<&RoadmapWrites> {
        self.roadmaps.get(&tree)
    }

    pub fn overlay(&self, tree: TreeId) -> Option<&OverlayWrites> {
        self.overlays.get(&tree)
    }

    pub fn touches_openings(&self) -> bool {
        !self.overlays.is_empty() || self.roadmaps.values().any(RoadmapWrites::touches_openings)
    }

    pub fn is_empty(&self) -> bool {
        self.roadmaps.is_empty() && self.overlays.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StepRegister {
    Life,
    Label,
    Icon,
    Color,
    Ord,
    Status,
    Description,
    Links,
    Branch,
}

impl Record for Step {
    type Key = StepId;
    type Register = StepRegister;

    const LIFE: Option<StepRegister> = Some(StepRegister::Life);

    fn key(&self) -> StepId {
        self.id().clone()
    }

    fn with_register(self, register: StepRegister, written: &Step) -> Step {
        match register {
            StepRegister::Life => self.with_present(written.present()),
            StepRegister::Label => self.with_label(written.label().to_owned()),
            StepRegister::Icon => self.with_icon(written.icon().to_owned()),
            StepRegister::Color => self.with_color(written.color()),
            StepRegister::Ord => self.with_ord(written.ord().clone()),
            StepRegister::Status => self.with_status(written.status()),
            StepRegister::Description => self.with_description(written.description().to_owned()),
            StepRegister::Links => self.with_links(written.links().to_vec()),
            StepRegister::Branch => self.with_branch(written.branch().cloned()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeRegister {
    Life,
}

impl Record for Edge {
    type Key = EdgeKey;
    type Register = EdgeRegister;

    const LIFE: Option<EdgeRegister> = Some(EdgeRegister::Life);

    fn key(&self) -> EdgeKey {
        Edge::key(self)
    }

    fn with_register(self, register: EdgeRegister, written: &Edge) -> Edge {
        match register {
            EdgeRegister::Life => self.with_present(written.present()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KindRegister {
    Life,
    Hue,
    Label,
    Description,
    Ord,
}

impl Record for Kind {
    type Key = KindId;
    type Register = KindRegister;

    const LIFE: Option<KindRegister> = Some(KindRegister::Life);

    fn key(&self) -> KindId {
        self.id().clone()
    }

    fn with_register(self, register: KindRegister, written: &Kind) -> Kind {
        match register {
            KindRegister::Life => self.with_present(written.present()),
            KindRegister::Hue => self.with_hue(written.hue()),
            KindRegister::Label => self.with_label(written.label().to_owned()),
            KindRegister::Description => self.with_description(written.description().to_owned()),
            KindRegister::Ord => self.with_ord(written.ord().clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarkRegister {
    Mark,
}

impl Record for Mark {
    type Key = StepId;
    type Register = MarkRegister;

    const LIFE: Option<MarkRegister> = None;

    fn key(&self) -> StepId {
        self.step().clone()
    }

    fn with_register(self, register: MarkRegister, written: &Mark) -> Mark {
        match register {
            MarkRegister::Mark => written.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PointerRegister {
    Life,
    Opens,
}

impl Record for Pointer {
    type Key = StepId;
    type Register = PointerRegister;

    const LIFE: Option<PointerRegister> = Some(PointerRegister::Life);

    fn key(&self) -> StepId {
        self.step().clone()
    }

    fn with_register(self, register: PointerRegister, written: &Pointer) -> Pointer {
        match register {
            PointerRegister::Life => self.with_present(written.present()),
            PointerRegister::Opens => {
                self.with_opens(written.opens()).with_set_at(written.set_at().clone())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetaRegister {
    Title,
    Guide,
    GuideInherited,
    Visibility,
    Reach,
    Root,
    Parent,
    Depth,
    ForkedFrom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayRecord {
    Progress,
    Pointer,
    Subtask,
    StepLink,
    StepNote,
}

impl OverlayRecord {
    pub fn owners_only() -> [OverlayRecord; 4] {
        [
            OverlayRecord::Pointer,
            OverlayRecord::Subtask,
            OverlayRecord::StepLink,
            OverlayRecord::StepNote,
        ]
    }

    pub fn noun(self) -> &'static str {
        match self {
            OverlayRecord::Progress => "mark",
            OverlayRecord::Pointer => "pointer",
            OverlayRecord::Subtask => "subtask",
            OverlayRecord::StepLink => "step link",
            OverlayRecord::StepNote => "step note",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageRegister {
    ThreadId,
    Role,
    Replica,
    Text,
    State,
    Truncated,
    Refusal,
    Calls,
    Receipts,
    ProposalId,
    Pictures,
    At,
}

impl MessageRegister {
    pub fn final_once_the_turn_ended() -> [MessageRegister; 4] {
        [
            MessageRegister::State,
            MessageRegister::Text,
            MessageRegister::Calls,
            MessageRegister::Receipts,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            MessageRegister::ThreadId => "threadId",
            MessageRegister::Role => "role",
            MessageRegister::Replica => "replica",
            MessageRegister::Text => "text",
            MessageRegister::State => "state",
            MessageRegister::Truncated => "truncated",
            MessageRegister::Refusal => "refusal",
            MessageRegister::Calls => "calls",
            MessageRegister::Receipts => "receipts",
            MessageRegister::ProposalId => "proposalId",
            MessageRegister::Pictures => "pictures",
            MessageRegister::At => "at",
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use proptest::test_runner::TestRunner;

    use crate::ids::FracKey;
    use crate::records::Hue;
    use crate::time::RecordStamp;

    use super::*;

    #[test]
    fn merged_writes_land_as_the_writes_one_after_another_and_merge_in_any_grouping() {
        let registers = prop::sample::subsequence(
            vec![
                StepRegister::Life,
                StepRegister::Label,
                StepRegister::Icon,
                StepRegister::Color,
            ],
            0..=4,
        );
        let write = (0..3usize, 0..3usize, any::<bool>(), registers);
        let held = prop::option::of((0..3usize, 0..3usize, any::<bool>()));
        let mut runner = TestRunner::deterministic();

        let outcome = runner.run(
            &(held, write.clone(), write.clone(), write),
            |(held, first, second, third)| {
                let step = |(label, icon, present): (usize, usize, bool)| {
                    let id = StepId::new("Big task").unwrap();
                    Step::new(id, RecordStamp::Unstamped, FracKey::new("a0"))
                        .with_label(format!("Label {label}"))
                        .with_icon(format!("icon-{icon}"))
                        .with_color(Hue::palette()[label])
                        .with_present(present)
                };
                let write = |(label, icon, present, registers): (usize, usize, bool, Vec<_>)| {
                    Write::new(step((label, icon, present)), &registers)
                };
                let held = held.map(step);
                let [first, second, third] = [first, second, third].map(write);

                let in_sequence = second.onto(Some(&first.onto(held.as_ref())));
                let merged = first.clone().merge(second.clone());
                prop_assert_eq!(merged.onto(held.as_ref()), in_sequence);

                let grouped_left = first.clone().merge(second.clone()).merge(third.clone());
                let grouped_right = first.merge(second.merge(third));
                prop_assert_eq!(grouped_left, grouped_right);

                Ok(())
            },
        );

        assert_eq!(outcome, Ok(()));
    }
}
