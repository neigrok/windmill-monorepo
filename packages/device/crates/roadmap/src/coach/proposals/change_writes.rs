use std::collections::BTreeSet;

use product_roadmap::ids::{FracKey, KindId, StepId};
use product_roadmap::intent::{
    EdgeRegister, KindRegister, MarkRegister, OverlayWrites, Record, RoadmapWrites, StepRegister,
    Write, Writes,
};
use product_roadmap::reads::effects::Effects;
use product_roadmap::reads::graph::{FollowGraph, StepState};
use product_roadmap::records::{
    Edge, EdgeKey, Hue, Kind, Life, LifeChange, Link, Mark, MarkStatus, Step,
};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::RecordStamp;

use crate::coach::proposals::base::BaseRegister;
use crate::coach::proposals::change::{Change, NewStep};
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing::StandingRoadmaps;
use crate::coach::standing_roadmap::{KnownState, StandingRoadmap};

// A record that a change writes, with the parts of it that it writes.
#[derive(Clone)]
pub enum RecordChange {
    Step(Write<Step>),
    Link(Write<Edge>),
    Kind(Write<Kind>),
    Mark(Write<Mark>),
}

impl RecordChange {
    fn step(step: Step, registers: &[StepRegister]) -> RecordChange {
        RecordChange::Step(Write::new(step, registers))
    }

    fn link(link: &EdgeKey, present: bool) -> RecordChange {
        let edge = link.edge().with_present(present);

        RecordChange::Link(Write::new(edge, &[EdgeRegister::Life]))
    }

    fn mark(step: &StepId, status: MarkStatus, out_of_order: bool) -> RecordChange {
        let mark = Mark::new(step.clone(), status, RecordStamp::Unstamped);

        RecordChange::Mark(Write::new(
            mark.with_out_of_order(out_of_order),
            &[MarkRegister::Mark],
        ))
    }

    pub fn registers(&self) -> Vec<BaseRegister> {
        match self {
            RecordChange::Step(write) => {
                let written = write.registers().iter();
                written.map(|&part| BaseRegister::step(write.record().id(), part)).collect()
            }
            RecordChange::Link(write) => vec![BaseRegister::link(&write.record().key())],
            RecordChange::Kind(write) => {
                let written = write.registers().iter();
                written.map(|&part| BaseRegister::kind(write.record().id(), part)).collect()
            }
            RecordChange::Mark(write) => {
                let written = write.registers().iter();
                written.map(|&part| BaseRegister::mark(write.record().step(), part)).collect()
            }
        }
    }

    // Whether the roadmap says all of it already. A step that never said its colour wears the one of none.
    fn stands_in(&self, roadmap: &Roadmap) -> bool {
        match self {
            RecordChange::Step(write) => roadmap.step(write.record().id()).is_some_and(|held| {
                let coloured = |step: Step| {
                    let color = step.color();
                    step.with_color(color)
                };
                coloured(write.onto(Some(held))) == coloured(held.clone())
            }),
            RecordChange::Link(write) => {
                let link = write.record();
                roadmap.has_edge(link.from(), link.to()) == link.present()
            }
            RecordChange::Kind(write) => {
                let held = roadmap.kind(write.record().id());
                held.is_some_and(|held| write.onto(Some(held)) == *held)
            }
            RecordChange::Mark(write) => {
                let held = roadmap.mark(write.record().step());
                held.is_some_and(|held| write.onto(Some(held)) == *held)
            }
        }
    }
}

// How many more of each a roadmap holds once a change is made. Fewer than before is no growth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Growth {
    pub steps: usize,
    pub links: usize,
    pub kinds: usize,
}

// What one change writes over a roadmap that shows every step and kind it names, and what the roadmap has against it.
#[derive(Default)]
pub struct ChangeWrites {
    writes: Vec<RecordChange>,
    // What a kind's new hue paints along, which the change does not go by.
    painted: Vec<RecordChange>,
    // A link it is about and does not write.
    named: Option<EdgeKey>,
    // Those that may close a loop.
    made_links: Vec<EdgeKey>,
    refusal: Option<RefusalCode>,
    mark_refusal: Option<RefusalCode>,
    // Where that does not follow from what it writes.
    is_unchanged: Option<bool>,
    removed: Option<StepId>,
}

impl ChangeWrites {
    // The graph is opened for the changes alone that go by it, which few of a long set do.
    pub fn new(
        change: &Change,
        roadmap: &Roadmap,
        roadmaps: &StandingRoadmaps,
    ) -> Result<ChangeWrites, CoachRefusal> {
        let tree = roadmap.tree();
        let opened = || roadmaps.open(&tree.text(), Some(tree));
        let words = |step: &StepId| Step::new(step.clone(), RecordStamp::Unstamped);
        let one = |write: RecordChange| ChangeWrites {
            writes: vec![write],
            ..ChangeWrites::default()
        };

        Ok(match change {
            Change::AddStep {
                step,
                prerequisites,
            } => {
                let ord = roadmap.next_step_ord(prerequisites.first());
                let mut writes = ChangeWrites::added(step, roadmap, Hue::UNNAMED, ord);
                let links = prerequisites.iter();
                let links = links.map(|from| EdgeKey::new(from.clone(), step.id().clone()));
                writes.extend(links.map(|link| RecordChange::link(&link, true)));
                ChangeWrites {
                    writes,
                    ..ChangeWrites::default()
                }
            }
            Change::RemoveStep(step) => {
                let standing = opened()?;
                let chosen = [step.clone()];
                let takes_all = Effects::new(standing.graph(), &chosen).takes_every_start();
                ChangeWrites {
                    refusal: takes_all.then_some(RefusalCode::TakesEveryStart),
                    removed: Some(step.clone()),
                    ..one(ChangeWrites::dying(step))
                }
            }
            Change::Rename { step, label } => one(RecordChange::step(
                words(step).with_label(label.clone()),
                &[StepRegister::Label],
            )),
            Change::Describe {
                step,
                description,
                links,
            } => one(ChangeWrites::reworded(
                step,
                None,
                description.as_deref(),
                links.as_deref(),
            )),
            Change::SetKind { step, kind } => {
                let hue = ChangeWrites::hue(roadmap, kind);
                one(RecordChange::step(
                    words(step).with_color(hue),
                    &[StepRegister::Color],
                ))
            }
            Change::Connect(link) => {
                let standing = opened()?;
                let followed = standing.graph().followed(link.to());
                let follows = followed.iter().any(|followed| followed.step().id() == link.from());
                ChangeWrites {
                    made_links: if follows {
                        Vec::new()
                    } else {
                        vec![link.clone()]
                    },
                    is_unchanged: Some(follows),
                    ..one(RecordChange::link(link, true))
                }
            }
            Change::Disconnect(link) => {
                // One that is there needs no graph to be found.
                match roadmap.has_edge(link.from(), link.to()) {
                    true => one(RecordChange::link(link, false)),
                    false => ChangeWrites::disconnected(link, &opened()?),
                }
            }
            Change::Merge {
                kept,
                removed,
                label,
                description,
            } => {
                let reworded = (label.is_some() || description.is_some()).then(|| {
                    let description = description.as_deref();
                    ChangeWrites::reworded(kept, label.as_deref(), description, None)
                });
                ChangeWrites::merged(kept, removed, reworded, roadmap)
            }
            Change::Split { step, parts } => ChangeWrites::split(step, parts, roadmap),
            Change::SetProgress { step, status } => {
                let standing = opened()?;
                let state = standing.state(step);
                let completes = *status == MarkStatus::Complete;
                let is_locked = state == Some(KnownState::Is(StepState::Locked));
                let is_complete = state == Some(KnownState::Is(StepState::Complete));
                let refusal = match roadmap.takes_mark(step) {
                    false => Some(RefusalCode::OpensRoadmap),
                    true => (completes && is_locked).then_some(RefusalCode::StepLocked),
                };
                ChangeWrites {
                    mark_refusal: refusal,
                    is_unchanged: Some(is_complete == completes),
                    ..one(RecordChange::mark(step, *status, false))
                }
            }
            Change::AddKind {
                kind,
                label,
                hue,
                description,
            } => {
                let present = roadmap.present_kinds().into_iter();
                let ords = present.filter_map(Kind::ord).filter(|ord| ord.integer().is_some());
                let ord = FracKey::after(ords.max());
                let made = Kind::new(kind.clone(), RecordStamp::Unstamped)
                    .with_hue(*hue)
                    .with_label(label.clone())
                    .with_description(description.clone())
                    .with_ord(ord);
                let every_part = [
                    KindRegister::Life,
                    KindRegister::Hue,
                    KindRegister::Label,
                    KindRegister::Description,
                    KindRegister::Ord,
                ];
                ChangeWrites {
                    refusal: ChangeWrites::worn(roadmap, *hue, kind),
                    ..one(RecordChange::Kind(Write::new(made, &every_part)))
                }
            }
            Change::RenameKind { kind, label } => {
                let kind = Kind::new(kind.clone(), RecordStamp::Unstamped);
                let kind = kind.with_label(label.clone());
                one(RecordChange::Kind(Write::new(kind, &[KindRegister::Label])))
            }
            Change::RecolorKind { kind, hue } => {
                let old = ChangeWrites::hue(roadmap, kind);
                let wearers = roadmap.steps().iter().filter(|step| step.color() == old);
                let painted = wearers.map(|step| {
                    RecordChange::step(words(step.id()).with_color(*hue), &[StepRegister::Color])
                });
                let recolored = Kind::new(kind.clone(), RecordStamp::Unstamped).with_hue(*hue);
                ChangeWrites {
                    painted: painted.collect(),
                    refusal: ChangeWrites::worn(roadmap, *hue, kind),
                    ..one(RecordChange::Kind(Write::new(
                        recolored,
                        &[KindRegister::Hue],
                    )))
                }
            }
        })
    }

    pub fn written(&self) -> &[RecordChange] {
        &self.writes
    }

    // The parts of the roadmap it goes by, in order: those it writes, and then a link it is about.
    pub fn registers(&self) -> Vec<BaseRegister> {
        let written = self.writes.iter().flat_map(RecordChange::registers);

        written.chain(self.named.as_ref().map(BaseRegister::link)).collect()
    }

    pub fn made_links(&self) -> &[EdgeKey] {
        &self.made_links
    }

    pub fn refusal(&self) -> Option<RefusalCode> {
        self.refusal
    }

    pub fn mark_refusal(&self) -> Option<RefusalCode> {
        self.mark_refusal
    }

    pub fn is_unchanged(&self, roadmap: &Roadmap) -> bool {
        let stands = || self.writes.iter().all(|write| write.stands_in(roadmap));

        self.is_unchanged.unwrap_or_else(stands)
    }

    pub fn removed(&self) -> Option<&StepId> {
        self.removed.as_ref()
    }

    pub fn growth(&self, roadmap: &Roadmap) -> Growth {
        let mut steps = 0;
        let mut links = 0;
        let mut kinds = 0;
        for write in &self.writes {
            match write {
                RecordChange::Step(write) => {
                    steps += ChangeWrites::growing(write, roadmap.step(write.record().id()));
                }
                RecordChange::Link(write) => {
                    let link = write.record();
                    links += ChangeWrites::growing(write, roadmap.edge(link.from(), link.to()));
                }
                RecordChange::Kind(write) => {
                    kinds += ChangeWrites::growing(write, roadmap.kind(write.record().id()));
                }
                RecordChange::Mark(_) => {}
            }
        }

        let grown = |by: isize| usize::try_from(by).unwrap_or(0);
        Growth {
            steps: grown(steps),
            links: grown(links),
            kinds: grown(kinds),
        }
    }

    pub fn writes(&self, roadmap: &Roadmap) -> Writes {
        let mut structure = RoadmapWrites::default();
        let mut marks = OverlayWrites::default();
        for write in self.writes.iter().chain(&self.painted).cloned() {
            match write {
                RecordChange::Step(write) => structure.add_step(write),
                RecordChange::Link(write) => structure.add_edge(write),
                RecordChange::Kind(write) => structure.add_kind(write),
                RecordChange::Mark(write) => marks.add_mark(write),
            }
        }

        Writes::new(roadmap.tree(), structure, marks)
    }

    // One more, one fewer, or as many.
    fn growing<R: Record + Life>(write: &Write<R>, held: Option<&R>) -> isize {
        match write.touched(held).life_change() {
            LifeChange::Came(_) => 1,
            LifeChange::Went(_) => -1,
            LifeChange::Stayed { .. } | LifeChange::Absent => 0,
        }
    }

    fn hue(roadmap: &Roadmap, kind: &KindId) -> Hue {
        roadmap.kind(kind).map_or(Hue::UNNAMED, Kind::hue)
    }

    // Two kinds never wear one hue, not even for a moment between two changes.
    fn worn(roadmap: &Roadmap, hue: Hue, kind: &KindId) -> Option<RefusalCode> {
        let mut others = roadmap.present_kinds().into_iter().filter(|other| other.id() != kind);

        others.any(|other| other.hue() == hue).then_some(RefusalCode::HueTaken)
    }

    fn dying(step: &StepId) -> RecordChange {
        let gone = Step::new(step.clone(), RecordStamp::Unstamped).with_present(false);

        RecordChange::step(gone, &[StepRegister::Life])
    }

    fn reworded(
        step: &StepId,
        label: Option<&str>,
        description: Option<&str>,
        links: Option<&[Link]>,
    ) -> RecordChange {
        let said = [
            label.map(|_| StepRegister::Label),
            description.map(|_| StepRegister::Description),
            links.map(|_| StepRegister::Links),
        ];
        let said: Vec<StepRegister> = said.into_iter().flatten().collect();

        let step = Step::new(step.clone(), RecordStamp::Unstamped)
            .with_label(label.unwrap_or_default().to_owned())
            .with_description(description.unwrap_or_default().to_owned())
            .with_links(links.unwrap_or_default().to_vec());
        RecordChange::step(step, &said)
    }

    // A new step, which wears its kind's hue, and where it names none the one given.
    fn added(new: &NewStep, roadmap: &Roadmap, unnamed: Hue, ord: FracKey) -> Vec<RecordChange> {
        let hue = new.kind().map_or(unnamed, |kind| ChangeWrites::hue(roadmap, kind));
        let step = Step::new(new.id().clone(), RecordStamp::Unstamped)
            .with_label(new.label().to_owned())
            .with_color(hue)
            .with_description(new.description().to_owned())
            .with_links(new.links().to_vec())
            .with_ord(ord);
        let written = [
            StepRegister::Life,
            StepRegister::Label,
            StepRegister::Color,
            StepRegister::Description,
            StepRegister::Links,
            StepRegister::Ord,
        ];

        vec![RecordChange::step(step, &written)]
    }

    // Of a step followed through deleted ones alone, each link by which it is reached goes. The link between the two is named all the same, so that one the turn read and that is gone since tells of a changed roadmap.
    fn disconnected(link: &EdgeKey, standing: &StandingRoadmap<'_>) -> ChangeWrites {
        let followed = standing.graph().followed(link.to()).into_iter();
        let through = followed.filter(|followed| followed.step().id() == link.from());
        let through = through.flat_map(|followed| followed.linked_from().to_vec());
        let writes = through.map(|from| {
            let link = EdgeKey::new(from.clone(), link.to().clone());
            RecordChange::link(&link, false)
        });

        ChangeWrites {
            writes: writes.collect(),
            named: Some(link.clone()),
            ..ChangeWrites::default()
        }
    }

    fn touching(roadmap: &Roadmap, step: &StepId) -> Vec<EdgeKey> {
        let links = roadmap.edges().iter().filter(|link| link.present());

        links.filter(|link| link.from() == step || link.to() == step).map(Edge::key).collect()
    }

    // The links of the step removed lead to and from the one kept, each once. One between the two goes with them.
    fn merged(
        kept: &StepId,
        removed: &StepId,
        reworded: Option<RecordChange>,
        roadmap: &Roadmap,
    ) -> ChangeWrites {
        let touching = ChangeWrites::touching(roadmap, removed);
        let mut made: Vec<EdgeKey> = Vec::new();
        for link in &touching {
            let leads_on = link.from() == removed;
            let other = if leads_on { link.to() } else { link.from() };
            let moved = match leads_on {
                true => EdgeKey::new(kept.clone(), other.clone()),
                false => EdgeKey::new(other.clone(), kept.clone()),
            };

            let is_between = ChangeWrites::is_reached(roadmap, other, kept, leads_on);
            let stands = roadmap.has_edge(moved.from(), moved.to()) || made.contains(&moved);
            if !is_between && other != removed && !stands {
                made.push(moved);
            }
        }

        let writes = reworded.into_iter();
        let writes = writes.chain(touching.iter().map(|link| RecordChange::link(link, false)));
        let writes = writes.chain([ChangeWrites::dying(removed)]);
        let writes = writes.chain(made.iter().map(|link| RecordChange::link(link, true)));
        ChangeWrites {
            writes: writes.collect(),
            made_links: made,
            removed: Some(removed.clone()),
            ..ChangeWrites::default()
        }
    }

    // Whether a link leads from one step to another as the graph reads it: at once, or through steps that are no more alone.
    fn is_reached(roadmap: &Roadmap, start: &StepId, target: &StepId, onward: bool) -> bool {
        let mut passed: BTreeSet<&StepId> = BTreeSet::from([start]);
        let mut pending = vec![start];
        while let Some(at) = pending.pop() {
            if at == target {
                return true;
            }
            if roadmap.has_step(at) {
                continue;
            }

            for link in roadmap.edges().iter().filter(|link| link.present()) {
                let (near, far) = match onward {
                    true => (link.from(), link.to()),
                    false => (link.to(), link.from()),
                };
                if near == at && passed.insert(far) {
                    pending.push(far);
                }
            }
        }
        false
    }

    // The step becomes its parts, side by side: each follows what it followed, leads where it led, and takes its mark.
    fn split(step: &StepId, parts: &[NewStep], roadmap: &Roadmap) -> ChangeWrites {
        let touching = ChangeWrites::touching(roadmap, step);
        let others = touching.iter().filter(|link| link.from() != link.to());
        let before: Vec<&StepId> =
            others.clone().map(EdgeKey::from).filter(|&from| from != step).collect();
        let after: Vec<&StepId> = others.map(EdgeKey::to).filter(|&to| to != step).collect();
        let color = roadmap.step(step).map_or(Hue::UNNAMED, Step::color);
        let mark = roadmap.mark(step);

        let mut writes: Vec<RecordChange> =
            touching.iter().map(|link| RecordChange::link(link, false)).collect();
        writes.push(ChangeWrites::dying(step));
        let mut made_links = Vec::new();
        let mut ord = roadmap.next_step_ord(before.first().copied());
        for part in parts {
            let next = FracKey::after(Some(&ord));
            writes.extend(ChangeWrites::added(part, roadmap, color, ord));
            writes.extend(
                mark.map(|mark| RecordChange::mark(part.id(), mark.status(), mark.out_of_order())),
            );
            ord = next;

            let id = part.id();
            made_links.extend(before.iter().map(|&from| EdgeKey::new(from.clone(), id.clone())));
            made_links.extend(after.iter().map(|&to| EdgeKey::new(id.clone(), to.clone())));
        }
        writes.extend(made_links.iter().map(|link| RecordChange::link(link, true)));

        ChangeWrites {
            writes,
            made_links,
            removed: Some(step.clone()),
            ..ChangeWrites::default()
        }
    }

    // Whether one of the links lies on a loop that a step of the roadmap stands on.
    pub fn closes_loop(roadmap: &Roadmap, links: &[EdgeKey]) -> bool {
        if links.is_empty() {
            return false;
        }

        let graph = FollowGraph::new(roadmap, &[]);
        let loops = graph.cycles().into_iter();
        let mut loops = loops.filter(|found| found.iter().any(|step| roadmap.has_step(step)));
        loops.any(|found| {
            links.iter().any(|link| found.contains(&link.from()) && found.contains(&link.to()))
        })
    }
}
