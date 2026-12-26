use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use crate::account::Account;
use crate::errors::{Capacity, LinksMode, PlanError, RowList, Unnamed};
use crate::ids::{FracKey, KindId, StepId, TreeId};
use crate::intent::{
    EdgeRegister, MarkRegister, OverlayWrites, RoadmapWrites, StepRegister, Write, Writes,
};
use crate::plans::marks::{self, AbsentSteps, MarkRequest, MarksAnswered, PlannedMarks};
use crate::plans::planned::{
    Caller, Grant, GraphProblems, HueChoice, Introduced, Planned, SentKind,
};
use crate::plans::pointers::{Opens, SentPointer, SentPointers};
use crate::records::{Edge, EdgeKey, Hue, Kind, Life, Link, MarkStatus, Step};
use crate::roadmap::Roadmap;
use crate::rules::step_writes::StepWrites;
use crate::time::RecordStamp;
use crate::values::{Links, StepDescription, StepIcon, StepLabel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrerequisiteMode {
    Merge,
    Replace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraftNode {
    step: StepId,
    label: Option<StepLabel>,
    icon: Option<StepIcon>,
    hue: HueChoice,
    order: Option<FracKey>,
    status: Option<MarkStatus>,
    description: Option<StepDescription>,
    links: Option<Links>,
    opens: Option<Opens>,
    prerequisites: Option<Vec<StepId>>,
}

impl GraftNode {
    pub fn new(step: StepId) -> GraftNode {
        GraftNode {
            step,
            label: None,
            icon: None,
            hue: HueChoice::default(),
            order: None,
            status: None,
            description: None,
            links: None,
            opens: None,
            prerequisites: None,
        }
    }

    pub fn with_label(self, label: StepLabel) -> GraftNode {
        GraftNode {
            label: Some(label),
            ..self
        }
    }

    pub fn with_icon(self, icon: StepIcon) -> GraftNode {
        GraftNode {
            icon: Some(icon),
            ..self
        }
    }

    pub fn with_hue(self, hue: HueChoice) -> GraftNode {
        GraftNode { hue, ..self }
    }

    pub fn with_order(self, order: FracKey) -> GraftNode {
        GraftNode {
            order: Some(order),
            ..self
        }
    }

    pub fn with_status(self, status: MarkStatus) -> GraftNode {
        GraftNode {
            status: Some(status),
            ..self
        }
    }

    pub fn with_description(self, description: StepDescription) -> GraftNode {
        GraftNode {
            description: Some(description),
            ..self
        }
    }

    pub fn with_links(self, links: Links) -> GraftNode {
        GraftNode {
            links: Some(links),
            ..self
        }
    }

    pub fn with_opens(self, opens: Opens) -> GraftNode {
        GraftNode {
            opens: Some(opens),
            ..self
        }
    }

    pub fn with_prerequisites(self, prerequisites: Vec<StepId>) -> GraftNode {
        GraftNode {
            prerequisites: Some(prerequisites),
            ..self
        }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn hue(&self) -> &HueChoice {
        &self.hue
    }

    pub fn opens(&self) -> Option<Opens> {
        self.opens
    }

    pub fn prerequisites(&self) -> &[StepId] {
        self.prerequisites.as_deref().unwrap_or_default()
    }

    pub fn omits_prerequisites(&self) -> bool {
        self.prerequisites.is_none()
    }

    pub fn placed_order(&self) -> Option<&FracKey> {
        self.order.as_ref().filter(|order| order.integer().is_some())
    }

    pub fn shown_links(&self, row: usize, held: &[Link]) -> Result<Option<Links>, PlanError> {
        let Some(links) = &self.links else {
            return Ok(None);
        };

        let shown = links.clone().shown(held).map_err(|error| PlanError::Links {
            row: Some(row),
            mode: LinksMode::Replace,
            error,
        })?;
        Ok(Some(shown))
    }

    pub fn step_write(
        &self,
        held: Option<&Step>,
        color: Option<Hue>,
        links: Option<&Links>,
        new_ord: Option<&FracKey>,
    ) -> Option<Write<Step>> {
        let mut registers = Vec::new();
        let mut written = match held {
            Some(held) => held.clone(),
            None => Step::new(self.step.clone(), RecordStamp::Unstamped)
                .with_ord(FracKey::new(FracKey::FIRST)),
        };
        if !held.is_some_and(Life::present) {
            written = written.with_present(true);
            registers.push(StepRegister::Life);
        }

        let label = self.label.as_ref();
        if let Some(label) =
            label.filter(|label| held.is_none_or(|step| step.label() != label.as_str()))
        {
            written = written.with_label(label.as_str().to_owned());
            registers.push(StepRegister::Label);
        }
        let icon = self.icon.as_ref();
        if let Some(icon) = icon.filter(|icon| held.is_none_or(|step| step.icon() != icon.as_str()))
        {
            written = written.with_icon(icon.as_str().to_owned());
            registers.push(StepRegister::Icon);
        }
        if let Some(color) = color.filter(|&color| held.is_none_or(|step| step.color() != color)) {
            written = written.with_color(color);
            registers.push(StepRegister::Color);
        }
        let order =
            self.placed_order().filter(|&order| held.is_none_or(|step| step.ord() != Some(order)));
        if let Some(order) = order.or(new_ord) {
            written = written.with_ord(order.clone());
            registers.push(StepRegister::Ord);
        }
        let status = self.status;
        if let Some(status) =
            status.filter(|&status| held.is_none_or(|step| step.status() != Some(status)))
        {
            written = written.with_status(Some(status));
            registers.push(StepRegister::Status);
        }
        let description = self.description.as_ref();
        if let Some(description) = description.filter(|description| {
            held.is_none_or(|step| step.description() != description.as_str())
        }) {
            written = written.with_description(description.as_str().to_owned());
            registers.push(StepRegister::Description);
        }
        if let Some(links) =
            links.filter(|links| held.is_none_or(|step| step.links() != links.links()))
        {
            written = written.with_links(links.links().to_vec());
            registers.push(StepRegister::Links);
        }

        if registers.is_empty() {
            return None;
        }
        Some(Write::new(written, &registers))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graft {
    nodes: Vec<GraftNode>,
    kinds: Vec<SentKind>,
    marks: Vec<MarkRequest>,
    tombstones: BTreeSet<StepId>,
    branches: BTreeSet<TreeId>,
    mode: PrerequisiteMode,
}

impl Graft {
    pub const MAX_MARKS: usize = 1000;
    pub const MAX_TOMBSTONES: usize = 500;
    pub const MAX_BRANCHES: usize = 500;

    pub fn new(
        nodes: Vec<GraftNode>,
        kinds: Vec<SentKind>,
        marks: Vec<MarkRequest>,
        tombstones: Vec<StepId>,
        branches: BTreeSet<TreeId>,
        mode: PrerequisiteMode,
    ) -> Result<Graft, PlanError> {
        let mut rows_by_step: BTreeMap<&StepId, usize> = BTreeMap::new();
        for (row, node) in nodes.iter().enumerate() {
            match rows_by_step.entry(node.step()) {
                Entry::Occupied(first) => {
                    return Err(PlanError::RepeatedStep {
                        list: RowList::Nodes,
                        row,
                        step: node.step().clone(),
                        first_row: *first.get(),
                    });
                }
                Entry::Vacant(vacant) => {
                    vacant.insert(row);
                }
            }
        }

        let mut rows_by_mark: BTreeMap<&StepId, usize> = BTreeMap::new();
        for (row, mark) in marks.iter().enumerate() {
            match rows_by_mark.entry(mark.step()) {
                Entry::Occupied(first) => {
                    return Err(PlanError::RepeatedStep {
                        list: RowList::Marks,
                        row,
                        step: mark.step().clone(),
                        first_row: *first.get(),
                    });
                }
                Entry::Vacant(vacant) => {
                    vacant.insert(row);
                }
            }
        }

        let mut rows_by_kind: BTreeMap<&KindId, usize> = BTreeMap::new();
        for (row, kind) in kinds.iter().enumerate() {
            match rows_by_kind.entry(kind.kind()) {
                Entry::Occupied(first) => {
                    return Err(PlanError::RepeatedKind {
                        row,
                        kind: kind.kind().clone(),
                        first_row: *first.get(),
                    });
                }
                Entry::Vacant(vacant) => {
                    vacant.insert(row);
                }
            }
        }

        if marks.len() > Graft::MAX_MARKS {
            return Err(PlanError::RowCount {
                list: RowList::Marks,
                rows: marks.len(),
                max_rows: Graft::MAX_MARKS,
            });
        }
        if tombstones.len() > Graft::MAX_TOMBSTONES {
            return Err(PlanError::RowCount {
                list: RowList::Tombstones,
                rows: tombstones.len(),
                max_rows: Graft::MAX_TOMBSTONES,
            });
        }
        if branches.len() > Graft::MAX_BRANCHES {
            return Err(PlanError::RowCount {
                list: RowList::Branches,
                rows: branches.len(),
                max_rows: Graft::MAX_BRANCHES,
            });
        }

        let tombstones: BTreeSet<StepId> = tombstones.into_iter().collect();
        let also_sent: Vec<StepId> =
            tombstones.iter().filter(|&step| rows_by_step.contains_key(step)).cloned().collect();
        if !also_sent.is_empty() {
            return Err(PlanError::TombstoneAlsoSent { steps: also_sent });
        }

        for (row, node) in nodes.iter().enumerate() {
            let tombstoned_prerequisite =
                node.prerequisites().iter().find(|&prerequisite| tombstones.contains(prerequisite));
            if let Some(prerequisite) = tombstoned_prerequisite {
                return Err(PlanError::TombstonePrerequisite {
                    row,
                    step: prerequisite.clone(),
                });
            }
        }

        Ok(Graft {
            nodes,
            kinds,
            marks,
            tombstones,
            branches,
            mode,
        })
    }

    pub fn nodes(&self) -> &[GraftNode] {
        &self.nodes
    }

    pub fn kinds(&self) -> &[SentKind] {
        &self.kinds
    }

    pub fn marks(&self) -> &[MarkRequest] {
        &self.marks
    }

    pub fn tombstones(&self) -> &BTreeSet<StepId> {
        &self.tombstones
    }

    pub fn branches(&self) -> &BTreeSet<TreeId> {
        &self.branches
    }

    pub fn mode(&self) -> PrerequisiteMode {
        self.mode
    }

    pub fn shown_links(&self, roadmap: &Roadmap) -> Result<BTreeMap<&StepId, Links>, PlanError> {
        let mut shown = BTreeMap::new();
        for (row, node) in self.nodes.iter().enumerate() {
            let held = roadmap.step(node.step()).map_or(&[][..], Step::links);
            if let Some(links) = node.shown_links(row, held)? {
                shown.insert(node.step(), links);
            }
        }

        Ok(shown)
    }

    pub fn sent_pointers(&self) -> SentPointers {
        let mut sent_pointers = SentPointers::default();
        for (row, node) in self.nodes.iter().enumerate() {
            if let Some(opens) = node.opens() {
                let step = node.step().clone();
                sent_pointers.add(SentPointer::new(Some(row), step, opens));
            }
        }

        sent_pointers
    }

    pub fn refuse_taken_hues(&self, roadmap: &Roadmap) -> Result<(), PlanError> {
        let sent: BTreeSet<&KindId> = self.kinds.iter().map(SentKind::kind).collect();
        let mut hue_owners: BTreeMap<Hue, &KindId> = roadmap
            .present_kinds()
            .into_iter()
            .filter(|kind| !sent.contains(kind.id()))
            .map(|kind| (kind.hue(), kind.id()))
            .collect();

        for (row, kind) in self.kinds.iter().enumerate() {
            match hue_owners.entry(kind.hue()) {
                Entry::Occupied(owner) => {
                    return Err(PlanError::HueTaken {
                        row: Some(row),
                        hue: kind.hue(),
                        owner: (*owner.get()).clone(),
                    });
                }
                Entry::Vacant(vacant) => {
                    vacant.insert(kind.kind());
                }
            }
        }

        Ok(())
    }

    pub fn kinds_after(&self, roadmap: &Roadmap) -> usize {
        let kept_count =
            roadmap.present_kinds().iter().filter(|kind| !self.sends_kind(kind.id())).count();

        kept_count + self.kinds.len()
    }

    pub fn sends_kind(&self, kind: &KindId) -> bool {
        self.kinds.iter().any(|sent| sent.kind() == kind)
    }

    pub fn unnamed(&self, roadmap: &Roadmap, repaint: &Repaint) -> Vec<Unnamed> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.hue().is_empty() && !roadmap.has_step(node.step()))
            .filter(|(_, node)| {
                roadmap.step(node.step()).is_none_or(|step| step.written_color().is_none())
            })
            .filter(|(_, node)| repaint.color(node.step()).is_none())
            .map(|(row, node)| Unnamed::new(Some(row), Some(node.step().clone())))
            .collect()
    }

    pub fn landed_legend(&self, roadmap: &Roadmap) -> Vec<Kind> {
        let sent: BTreeMap<&KindId, &SentKind> =
            self.kinds.iter().map(|kind| (kind.kind(), kind)).collect();

        let held = roadmap.present_kinds().into_iter().map(|kind| match sent.get(kind.id()) {
            Some(sent) => sent.landed_on(kind.clone()),
            None => kind.clone(),
        });
        let brought =
            self.kinds.iter().filter(|sent| !roadmap.has_kind(sent.kind())).map(
                |sent| match roadmap.kind(sent.kind()) {
                    Some(removed) => sent.landed_on(removed.clone()),
                    None => {
                        let unplaced = FracKey::new(FracKey::FIRST);
                        sent.landed_on(
                            Kind::new(sent.kind().clone(), RecordStamp::Unstamped)
                                .with_ord(unplaced),
                        )
                    }
                },
            );

        held.chain(brought).collect()
    }

    pub fn node_collisions(&self, roadmap: &Roadmap) -> Vec<StepId> {
        self.nodes
            .iter()
            .map(GraftNode::step)
            .filter(|&step| roadmap.has_step(step))
            .cloned()
            .collect()
    }

    pub fn kind_collisions(&self, roadmap: &Roadmap) -> Vec<KindId> {
        self.kinds
            .iter()
            .map(SentKind::kind)
            .filter(|&kind| roadmap.has_kind(kind))
            .cloned()
            .collect()
    }

    pub fn placed_step_ords(&self, roadmap: &Roadmap) -> BTreeMap<StepId, FracKey> {
        let unplaced: BTreeSet<&StepId> = self
            .nodes
            .iter()
            .filter(|node| roadmap.step(node.step()).is_none() && node.placed_order().is_none())
            .map(GraftNode::step)
            .collect();

        let mut last = roadmap.last_step_ord().cloned();
        let mut placed = BTreeMap::new();
        for step in unplaced {
            let ord = FracKey::after(last.as_ref());
            last = Some(ord.clone());
            placed.insert(step.clone(), ord);
        }
        placed
    }

    pub fn placed_kind_ords(&self, roadmap: &Roadmap) -> BTreeMap<KindId, FracKey> {
        let unplaced: BTreeSet<&KindId> = self
            .kinds
            .iter()
            .map(SentKind::kind)
            .filter(|&kind| roadmap.kind(kind).is_none())
            .collect();

        let mut last = roadmap.last_kind_ord().cloned();
        let mut placed = BTreeMap::new();
        for kind in unplaced {
            let ord = FracKey::after(last.as_ref());
            last = Some(ord.clone());
            placed.insert(kind.clone(), ord);
        }
        placed
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Footprint {
    kept: Vec<Edge>,
    replaced: Vec<Edge>,
    tombstoned_steps: Vec<StepId>,
    tombstoned_edges: Vec<Edge>,
}

impl Footprint {
    pub fn new(roadmap: &Roadmap, graft: &Graft) -> Footprint {
        let tombstoned = graft.tombstones();
        let resent: BTreeMap<&StepId, &GraftNode> = graft
            .nodes()
            .iter()
            .filter(|node| roadmap.step(node.step()).is_some())
            .map(|node| (node.step(), node))
            .collect();

        let mut kept = Vec::new();
        let mut replaced = Vec::new();
        let mut tombstoned_edges = Vec::new();
        for edge in roadmap.edges().iter().filter(|edge| edge.present()) {
            if tombstoned.contains(edge.from()) || tombstoned.contains(edge.to()) {
                tombstoned_edges.push(edge.clone());
                continue;
            }

            let Some(node) = resent.get(edge.to()) else {
                continue;
            };
            if node.prerequisites().contains(edge.from()) {
                continue;
            }

            match (graft.mode(), node.omits_prerequisites()) {
                (PrerequisiteMode::Merge, _) | (PrerequisiteMode::Replace, true) => {
                    kept.push(edge.clone());
                }
                (PrerequisiteMode::Replace, false) => replaced.push(edge.clone()),
            }
        }

        let tombstoned_steps =
            graft.tombstones().iter().filter(|&step| roadmap.has_step(step)).cloned().collect();

        Footprint {
            kept,
            replaced,
            tombstoned_steps,
            tombstoned_edges,
        }
    }

    pub fn kept(&self) -> &[Edge] {
        &self.kept
    }

    pub fn replaced(&self) -> &[Edge] {
        &self.replaced
    }

    pub fn tombstoned_steps(&self) -> &[StepId] {
        &self.tombstoned_steps
    }

    pub fn tombstoned_edges(&self) -> &[Edge] {
        &self.tombstoned_edges
    }

    pub fn steps_after(&self, roadmap: &Roadmap, graft: &Graft) -> usize {
        let new_count = graft.nodes().iter().filter(|node| !roadmap.has_step(node.step())).count();

        roadmap.present_steps() + new_count - self.tombstoned_steps.len()
    }

    pub fn edges_after(&self, roadmap: &Roadmap, graft: &Graft) -> usize {
        let new_edges: BTreeSet<EdgeKey> = graft
            .nodes()
            .iter()
            .flat_map(|node| {
                node.prerequisites()
                    .iter()
                    .map(|prerequisite| EdgeKey::new(prerequisite.clone(), node.step().clone()))
            })
            .filter(|edge| !roadmap.has_edge(edge.from(), edge.to()))
            .collect();
        let ended_count = self.replaced.len() + self.tombstoned_edges.len();

        roadmap.present_edges() + new_edges.len() - ended_count
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repaint {
    colors: BTreeMap<StepId, Hue>,
    present_steps: usize,
    rehued: bool,
}

impl Repaint {
    pub fn new(roadmap: &Roadmap, graft: &Graft) -> Repaint {
        let rehues: BTreeMap<Hue, Hue> = graft
            .kinds()
            .iter()
            .filter_map(|sent| {
                let held = roadmap.kind(sent.kind()).filter(|kind| kind.present())?;
                (held.hue() != sent.hue()).then_some((held.hue(), sent.hue()))
            })
            .collect();
        let left_to_the_batch: BTreeSet<&StepId> = graft
            .nodes()
            .iter()
            .filter(|node| {
                let color_lands = node.hue().color().is_some_and(|color| {
                    roadmap.step(node.step()).is_none_or(|held| held.color() != color)
                });
                node.hue().kind().is_some() || color_lands
            })
            .map(GraftNode::step)
            .collect();

        let mut colors = BTreeMap::new();
        let mut present_steps = 0;
        for step in roadmap.steps().iter().filter(|step| !left_to_the_batch.contains(step.id())) {
            let Some(&hue) = rehues.get(&step.color()) else {
                continue;
            };

            colors.insert(step.id().clone(), hue);
            if step.present() {
                present_steps += 1;
            }
        }

        Repaint {
            colors,
            present_steps,
            rehued: !rehues.is_empty(),
        }
    }

    pub fn color(&self, step: &StepId) -> Option<Hue> {
        self.colors.get(step).copied()
    }

    pub fn present_steps(&self) -> Option<usize> {
        self.rehued.then_some(self.present_steps)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphGrafted {
    node_collisions: Vec<StepId>,
    kind_collisions: Vec<KindId>,
    footprint: Footprint,
    repainted_steps: Option<usize>,
    opens_refused: Vec<StepId>,
    diagnostics: Introduced,
}

impl GraphGrafted {
    pub fn new(
        node_collisions: Vec<StepId>,
        kind_collisions: Vec<KindId>,
        footprint: Footprint,
        repainted_steps: Option<usize>,
        opens_refused: Vec<StepId>,
        diagnostics: Introduced,
    ) -> GraphGrafted {
        GraphGrafted {
            node_collisions,
            kind_collisions,
            footprint,
            repainted_steps,
            opens_refused,
            diagnostics,
        }
    }

    pub fn node_collisions(&self) -> &[StepId] {
        &self.node_collisions
    }

    pub fn kind_collisions(&self) -> &[KindId] {
        &self.kind_collisions
    }

    pub fn footprint(&self) -> &Footprint {
        &self.footprint
    }

    pub fn repainted_steps(&self) -> Option<usize> {
        self.repainted_steps
    }

    pub fn opens_refused(&self) -> &[StepId] {
        &self.opens_refused
    }

    pub fn diagnostics(&self) -> &Introduced {
        &self.diagnostics
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grafted {
    graph: GraphGrafted,
    marks: Option<MarksAnswered>,
    unchanged: bool,
}

impl Grafted {
    pub fn new(graph: GraphGrafted, marks: Option<MarksAnswered>, unchanged: bool) -> Grafted {
        Grafted {
            graph,
            marks,
            unchanged,
        }
    }

    pub fn graph(&self) -> &GraphGrafted {
        &self.graph
    }

    pub fn marks(&self) -> Option<&MarksAnswered> {
        self.marks.as_ref()
    }

    pub fn unchanged(&self) -> bool {
        self.unchanged
    }
}

pub fn plan(
    account: Account,
    caller: &Caller,
    tree: TreeId,
    graft: &Graft,
) -> Result<Planned<Grafted>, PlanError> {
    caller.require(Grant::Write)?;
    if !graft.tombstones().is_empty() {
        caller.require(Grant::Delete)?;
    }
    let roadmap = caller.writable_roadmap(&account, tree)?;

    let absent: Vec<StepId> =
        graft.tombstones().iter().filter(|&step| !roadmap.has_step(step)).cloned().collect();
    if !absent.is_empty() {
        return Err(PlanError::UnknownSteps {
            tree,
            steps: absent,
        });
    }
    let footprint = Footprint::new(roadmap, graft);
    StepWrites::new(&account, tree)
        .refuse_unconfirmed_branches(footprint.tombstoned_steps(), graft.branches())
        .map_err(PlanError::from)?;

    let shown_links = graft.shown_links(roadmap)?;

    roadmap.refuse_growth(Capacity::Steps, footprint.steps_after(roadmap, graft))?;
    roadmap.refuse_growth(Capacity::Edges, footprint.edges_after(roadmap, graft))?;

    let sent_pointers = graft.sent_pointers();
    sent_pointers.refuse_foreign(&account, tree)?;
    let opens_refused = sent_pointers.refused(&account, tree);

    graft.refuse_taken_hues(roadmap)?;
    roadmap.refuse_growth(Capacity::Kinds, graft.kinds_after(roadmap))?;

    let landed_legend = graft.landed_legend(roadmap);
    let legend: Vec<&Kind> = landed_legend.iter().collect();
    let repaint = Repaint::new(roadmap, graft);
    let unnamed = graft.unnamed(roadmap, &repaint);
    HueChoice::refuse_unnamed(&legend, unnamed, !graft.kinds().is_empty())?;

    let mut colors = Vec::with_capacity(graft.nodes().len());
    for (row, node) in graft.nodes().iter().enumerate() {
        let held = roadmap.step(node.step());
        colors.push(node.hue().resolved(&legend, held, Some(row))?);
    }

    let placed_step_ords = graft.placed_step_ords(roadmap);
    let mut roadmap_writes = RoadmapWrites::default();
    for (node, color) in graft.nodes().iter().zip(colors) {
        let held = roadmap.step(node.step());
        let links = shown_links.get(node.step());
        let new_ord = placed_step_ords.get(node.step());
        if let Some(write) = node.step_write(held, color, links, new_ord) {
            roadmap_writes.add_step(write);
        }

        let new_prerequisites = node
            .prerequisites()
            .iter()
            .filter(|&prerequisite| !roadmap.has_edge(prerequisite, node.step()));
        for prerequisite in new_prerequisites {
            let edge = Edge::new(prerequisite.clone(), node.step().clone());
            roadmap_writes.add_edge(Write::new(edge, &[EdgeRegister::Life]));
        }
    }

    for step in roadmap.steps() {
        if let Some(hue) = repaint.color(step.id()) {
            let repainted = step.clone().with_color(hue);
            roadmap_writes.add_step(Write::new(repainted, &[StepRegister::Color]));
        }
    }

    for step in footprint.tombstoned_steps().iter().filter_map(|step| roadmap.step(step)) {
        let died = step.clone().with_present(false);
        roadmap_writes.add_step(Write::new(died, &[StepRegister::Life]));
    }
    for edge in footprint.replaced().iter().chain(footprint.tombstoned_edges()) {
        let died = edge.clone().with_present(false);
        roadmap_writes.add_edge(Write::new(died, &[EdgeRegister::Life]));
    }

    let placed_kind_ords = graft.placed_kind_ords(roadmap);
    for sent in graft.kinds() {
        let held = roadmap.kind(sent.kind());
        if let Some(write) = sent.kind_write(held, placed_kind_ords.get(sent.kind())) {
            roadmap_writes.add_kind(write);
        }
    }

    let mut overlay = OverlayWrites::default();
    for pointer in sent_pointers.pointer_writes(&account, tree) {
        overlay.add_pointer(pointer);
    }
    let completed = footprint
        .tombstoned_steps()
        .iter()
        .filter_map(|step| roadmap.mark(step))
        .filter(|mark| mark.is_complete());
    for mark in completed {
        let cleared = mark.clone().with_status(MarkStatus::Unmarked).with_out_of_order(false);
        overlay.add_mark(Write::new(cleared, &[MarkRegister::Mark]));
    }

    let node_collisions = graft.node_collisions(roadmap);
    let kind_collisions = graft.kind_collisions(roadmap);
    let repainted_steps = repaint.present_steps();

    let before = GraphProblems::new(roadmap);
    let graft_writes = Writes::new(tree, roadmap_writes, overlay);
    let after = account.with_writes(&graft_writes);
    let diagnostics =
        Introduced::new(&before, &after, tree).with_tree_loops(&after, tree, &graft_writes);

    let graph = GraphGrafted::new(
        node_collisions,
        kind_collisions,
        footprint,
        repainted_steps,
        opens_refused,
        diagnostics,
    );
    if graft.marks().is_empty() {
        let unchanged = marks::unchanged(Some(&graft_writes), None);
        let grafted = Grafted::new(graph, None, unchanged);
        return Ok(Planned::new(graft_writes, grafted));
    }

    let planned_marks =
        PlannedMarks::new(&after, caller, tree, graft.marks(), AbsentSteps::Skipped)?;
    let mark_writes = Writes::new(tree, RoadmapWrites::default(), planned_marks.overlay());
    let after = after.with_writes(&mark_writes);
    let roadmap = caller.readable_roadmap(&after, tree)?;
    let answered = planned_marks.answered(&after, roadmap);

    let unchanged = marks::unchanged(Some(&graft_writes), Some(&answered));
    let grafted = Grafted::new(graph, Some(answered), unchanged);
    Ok(Planned::new(graft_writes.merge(mark_writes), grafted))
}

#[cfg(test)]
mod tests {
    use crate::ids::AccountId;
    use crate::intent::{KindRegister, RecordWrites};
    use crate::plans::marks::MarkAnswer;
    use crate::reads::diagnostics::TreeLoop;
    use crate::records::{Mark, Meta, Pointer, Tree};

    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn kind(id: &str) -> KindId {
        KindId::new(id).unwrap()
    }

    fn account() -> Account {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let steps = vec![
            Step::new(step("Big task"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_color(Hue::Olive),
            Step::new(step("Small task"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a1"))
                .with_color(Hue::Olive),
            Step::new(step("Old task"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a2"))
                .with_color(Hue::Olive)
                .with_present(false),
            Step::new(step("Lost task"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a1"))
                .with_present(false),
        ];
        let edges = vec![
            Edge::new(step("Big task"), step("Small task")),
            Edge::new(step("Small task"), step("Old task")),
        ];
        let kinds = vec![
            Kind::new(kind("build"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_hue(Hue::Olive),
        ];
        let marks = vec![Mark::new(
            step("Big task"),
            MarkStatus::Complete,
            RecordStamp::Unstamped,
        )];
        let opened = TreeId::new("t_0000000000000002").unwrap();
        let pointers = vec![Pointer::new(
            step("Old task"),
            opened,
            RecordStamp::Unstamped,
        )];
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmap = Roadmap::new(tree, meta, steps, edges, kinds, marks, pointers).unwrap();

        let meta = Some(Meta::new("Opened".to_owned()));
        let back_steps =
            vec![Step::new(step("Back task"), RecordStamp::Unstamped).with_ord(FracKey::new("a0"))];
        let back_pointers = vec![Pointer::new(
            step("Back task"),
            tree,
            RecordStamp::Unstamped,
        )];
        let opened_roadmap = Roadmap::new(
            opened,
            meta,
            back_steps,
            vec![],
            vec![],
            vec![],
            back_pointers,
        )
        .unwrap();

        Account::new(
            AccountId::new("john-doe"),
            vec![Tree::new(tree, None), Tree::new(opened, None)],
            vec![roadmap, opened_roadmap],
        )
        .unwrap()
    }

    fn written_steps(planned: &Planned<Grafted>) -> Vec<(&str, Vec<StepRegister>, &str, Hue)> {
        let tree = TreeId::new("t_0000000000000001").unwrap();

        planned
            .writes()
            .roadmap(tree)
            .unwrap()
            .steps()
            .writes()
            .into_iter()
            .map(|write| {
                let step = write.record();
                let registers = write.registers().iter().copied().collect();
                (
                    step.id().as_str(),
                    registers,
                    step.ord().unwrap().as_str(),
                    step.color(),
                )
            })
            .collect()
    }

    fn written_edges(planned: &Planned<Grafted>) -> Vec<(&str, &str, bool)> {
        let tree = TreeId::new("t_0000000000000001").unwrap();

        planned
            .writes()
            .roadmap(tree)
            .unwrap()
            .edges()
            .writes()
            .into_iter()
            .map(|write| {
                let edge = write.record();
                (edge.from().as_str(), edge.to().as_str(), edge.present())
            })
            .collect()
    }

    #[test]
    fn a_graft_places_new_steps_by_id_after_the_last_key_and_replaces_the_edges_it_leaves_out() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let graft = Graft::new(
            vec![
                GraftNode::new(step("Zed task"))
                    .with_label(StepLabel::new("Zed").unwrap())
                    .with_hue(HueChoice::new(None, Some(kind("build")))),
                GraftNode::new(step("New task"))
                    .with_label(StepLabel::new("New").unwrap())
                    .with_hue(HueChoice::new(Some(Hue::Olive), None)),
                GraftNode::new(step("Small task")).with_prerequisites(vec![step("New task")]),
                GraftNode::new(step("Old task")).with_label(StepLabel::new("Old").unwrap()),
            ],
            vec![],
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Replace,
        )
        .unwrap();

        let planned = plan(account(), &john_doe, tree, &graft).unwrap();

        assert_eq!(
            written_steps(&planned),
            [
                (
                    "New task",
                    vec![
                        StepRegister::Life,
                        StepRegister::Label,
                        StepRegister::Color,
                        StepRegister::Ord,
                    ],
                    "a3",
                    Hue::Olive,
                ),
                (
                    "Old task",
                    vec![StepRegister::Life, StepRegister::Label],
                    "a2",
                    Hue::Olive
                ),
                (
                    "Zed task",
                    vec![
                        StepRegister::Life,
                        StepRegister::Label,
                        StepRegister::Color,
                        StepRegister::Ord,
                    ],
                    "a4",
                    Hue::Olive,
                ),
            ]
        );
        assert_eq!(
            written_edges(&planned),
            [
                ("Big task", "Small task", false),
                ("New task", "Small task", true)
            ]
        );
        assert_eq!(
            planned.writes().roadmap(tree).unwrap().kinds(),
            &RecordWrites::default()
        );
        assert_eq!(
            planned.receipt().graph().node_collisions(),
            [step("Small task")]
        );

        let before = account();
        let roadmap = before.roadmap(tree).unwrap();
        let footprint = planned.receipt().graph().footprint();
        assert_eq!(
            footprint.replaced(),
            [Edge::new(step("Big task"), step("Small task"))]
        );
        assert_eq!(
            footprint.kept(),
            [Edge::new(step("Small task"), step("Old task"))]
        );
        assert_eq!(footprint.steps_after(roadmap, &graft), 5);
        assert_eq!(footprint.edges_after(roadmap, &graft), 2);
        assert_eq!(
            (
                planned.receipt().graph().repainted_steps(),
                planned.receipt().unchanged()
            ),
            (None, false)
        );
    }

    #[test]
    fn a_graft_lands_a_loop_and_names_it_rewrites_no_colour_a_step_wears_and_a_step_it_brings_back_keeps_its_pointer()
     {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let graft = Graft::new(
            vec![
                GraftNode::new(step("Big task"))
                    .with_hue(HueChoice::new(Some(Hue::Olive), None))
                    .with_prerequisites(vec![step("Small task")]),
                GraftNode::new(step("Old task")).with_label(StepLabel::new("Old").unwrap()),
            ],
            vec![],
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();

        let planned = plan(account(), &john_doe, tree, &graft).unwrap();

        let overlay = planned.writes().overlay(tree);
        let diagnostics = planned.receipt().graph().diagnostics();
        assert_eq!(
            written_steps(&planned),
            [(
                "Old task",
                vec![StepRegister::Life, StepRegister::Label],
                "a2",
                Hue::Olive
            )]
        );
        assert_eq!(written_edges(&planned), [("Small task", "Big task", true)]);
        assert_eq!(
            (diagnostics.problems().cycles(), diagnostics.clean()),
            (&[vec![step("Big task"), step("Small task")]][..], false)
        );
        assert_eq!(diagnostics.tree_loops().entries(), []);
        assert_eq!(overlay, None);
        assert_eq!(planned.receipt().graph().opens_refused(), []);
    }

    #[test]
    fn a_graft_batch_is_refused_for_a_repeated_kind_a_repeated_mark_and_a_node_that_follows_a_tombstone()
     {
        let repeated_kind = Graft::new(
            vec![],
            vec![
                SentKind::new(kind("learn"), Hue::Gold),
                SentKind::new(kind("learn"), Hue::Sky),
            ],
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        );
        let follows_a_tombstone = Graft::new(
            vec![
                GraftNode::new(step("New task")),
                GraftNode::new(step("Last task")).with_prerequisites(vec![step("Small task")]),
            ],
            vec![],
            vec![],
            vec![step("Small task")],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        );

        let repeated_mark = Graft::new(
            vec![],
            vec![],
            vec![
                MarkRequest::new(step("Big task"), MarkStatus::Complete, false).unwrap(),
                MarkRequest::new(step("Big task"), MarkStatus::Unmarked, false).unwrap(),
            ],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        );

        assert_eq!(
            repeated_kind.map(|graft| graft.nodes().len()),
            Err(PlanError::RepeatedKind {
                row: 1,
                kind: kind("learn"),
                first_row: 0,
            })
        );
        assert_eq!(
            repeated_mark.map(|graft| graft.nodes().len()),
            Err(PlanError::RepeatedStep {
                list: RowList::Marks,
                row: 1,
                step: step("Big task"),
                first_row: 0,
            })
        );
        assert_eq!(
            follows_a_tombstone.map(|graft| graft.nodes().len()),
            Err(PlanError::TombstonePrerequisite {
                row: 1,
                step: step("Small task"),
            })
        );
    }

    #[test]
    fn a_graft_holds_its_tombstone_rows_to_the_cap_counting_each_repeat() {
        let mut tombstones: Vec<StepId> =
            (1..=500).map(|number| step(&format!("Task {number}"))).collect();
        tombstones.push(step("Task 1"));

        let graft = Graft::new(
            vec![],
            vec![],
            vec![],
            tombstones,
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        );

        assert_eq!(
            graft.map(|graft| graft.tombstones().len()),
            Err(PlanError::RowCount {
                list: RowList::Tombstones,
                rows: 501,
                max_rows: 500,
            })
        );
    }

    #[test]
    fn a_merge_keeps_the_edges_a_document_leaves_out_and_a_kind_sent_as_held_lands_nothing() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let nodes = |prerequisites: Option<Vec<StepId>>| {
            let small_task = GraftNode::new(step("Small task"));
            let small_task = match prerequisites {
                Some(prerequisites) => small_task.with_prerequisites(prerequisites),
                None => small_task,
            };
            vec![
                GraftNode::new(step("Last task"))
                    .with_hue(HueChoice::new(None, Some(kind("learn")))),
                small_task,
            ]
        };
        let kinds = vec![
            SentKind::new(kind("build"), Hue::Olive),
            SentKind::new(kind("learn"), Hue::Gold),
        ];
        let merged = Graft::new(
            nodes(Some(vec![step("Last task")])),
            kinds.clone(),
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();
        let replaced_without_prerequisites = Graft::new(
            nodes(None),
            kinds,
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Replace,
        )
        .unwrap();

        let planned = plan(account(), &john_doe, tree, &merged).unwrap();
        let kept = plan(account(), &john_doe, tree, &replaced_without_prerequisites).unwrap();

        let kinds: Vec<(&str, Vec<KindRegister>, &str, Hue)> = planned
            .writes()
            .roadmap(tree)
            .unwrap()
            .kinds()
            .writes()
            .into_iter()
            .map(|write| {
                let kind = write.record();
                let registers = write.registers().iter().copied().collect();
                (
                    kind.id().as_str(),
                    registers,
                    kind.ord().unwrap().as_str(),
                    kind.hue(),
                )
            })
            .collect();
        let held_edge = Edge::new(step("Big task"), step("Small task"));
        assert_eq!(
            written_steps(&planned),
            [(
                "Last task",
                vec![StepRegister::Life, StepRegister::Color, StepRegister::Ord],
                "a3",
                Hue::Gold,
            )]
        );
        assert_eq!(
            kinds,
            [(
                "learn",
                vec![KindRegister::Life, KindRegister::Hue, KindRegister::Ord],
                "a1",
                Hue::Gold,
            )]
        );
        assert_eq!(written_edges(&planned), [("Last task", "Small task", true)]);
        assert_eq!(
            planned.receipt().graph().footprint().kept(),
            std::slice::from_ref(&held_edge)
        );
        assert_eq!(kept.receipt().graph().footprint().kept(), [held_edge]);
        assert_eq!(kept.receipt().graph().footprint().replaced(), []);
        assert_eq!(planned.receipt().graph().kind_collisions(), [kind("build")]);
    }

    #[test]
    fn a_tombstone_needs_the_delete_grant_and_takes_its_edges_its_completion_and_its_marks() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let writer = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let deleter = Caller::new(
            AccountId::new("john-doe"),
            &[Grant::Read, Grant::Write, Grant::Delete],
        );
        let marks = vec![
            MarkRequest::new(step("Big task"), MarkStatus::Complete, false).unwrap(),
            MarkRequest::new(step("Small task"), MarkStatus::Complete, true).unwrap(),
        ];
        let graft = Graft::new(
            vec![],
            vec![],
            marks,
            vec![step("Big task")],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();

        let refused = plan(account(), &writer, tree, &graft);
        let planned = plan(account(), &deleter, tree, &graft).unwrap();

        let marks: Vec<(&str, MarkStatus, bool)> = planned
            .writes()
            .overlay(tree)
            .unwrap()
            .marks()
            .writes()
            .into_iter()
            .map(|write| {
                let mark = write.record();
                (mark.step().as_str(), mark.status(), mark.out_of_order())
            })
            .collect();
        let answered = planned.receipt().marks().unwrap();
        assert_eq!(
            refused.map(|planned| planned.receipt().unchanged()),
            Err(PlanError::NotGranted {
                grant: Grant::Delete
            })
        );
        assert_eq!(
            written_steps(&planned),
            [("Big task", vec![StepRegister::Life], "a0", Hue::Olive)]
        );
        assert_eq!(written_edges(&planned), [("Big task", "Small task", false)]);
        assert_eq!(
            marks,
            [
                ("Big task", MarkStatus::Unmarked, false),
                ("Small task", MarkStatus::Complete, true)
            ]
        );
        assert_eq!(answered.skipped(), [step("Big task")]);
        assert_eq!(
            answered.rows(),
            [MarkAnswer::Marked {
                step: step("Small task"),
                status: MarkStatus::Complete,
                prerequisites_met: true,
                acknowledged: true,
                unchanged: false,
            }]
        );
        assert_eq!(
            planned.receipt().graph().footprint().tombstoned_steps(),
            [step("Big task")]
        );
    }

    #[test]
    fn a_rehued_kind_repaints_only_the_steps_the_batch_neither_colours_nor_files_by_kind() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let graft = Graft::new(
            vec![
                GraftNode::new(step("Small task")).with_hue(HueChoice::new(Some(Hue::Gold), None)),
                GraftNode::new(step("Big task"))
                    .with_hue(HueChoice::new(None, Some(kind("build")))),
            ],
            vec![SentKind::new(kind("build"), Hue::Sky)],
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();

        let planned = plan(account(), &john_doe, tree, &graft).unwrap();

        let kinds: Vec<(&str, Vec<KindRegister>, Hue)> = planned
            .writes()
            .roadmap(tree)
            .unwrap()
            .kinds()
            .writes()
            .into_iter()
            .map(|write| {
                let registers = write.registers().iter().copied().collect();
                (
                    write.record().id().as_str(),
                    registers,
                    write.record().hue(),
                )
            })
            .collect();
        assert_eq!(
            written_steps(&planned),
            [
                ("Big task", vec![StepRegister::Color], "a0", Hue::Sky),
                ("Old task", vec![StepRegister::Color], "a2", Hue::Sky),
                ("Small task", vec![StepRegister::Color], "a1", Hue::Gold),
            ]
        );
        assert_eq!(kinds, [("build", vec![KindRegister::Hue], Hue::Sky)]);
        assert_eq!(planned.receipt().graph().repainted_steps(), Some(0));
        assert_eq!(planned.receipt().graph().kind_collisions(), [kind("build")]);
    }

    #[test]
    fn a_graft_is_refused_for_a_hue_a_kept_or_an_earlier_kind_wears_and_a_new_step_without_a_hue() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let taken = Graft::new(
            vec![],
            vec![SentKind::new(kind("learn"), Hue::Olive)],
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();
        let unnamed = Graft::new(
            vec![GraftNode::new(step("New task"))],
            vec![],
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();
        let unnamed_beside_a_kind = Graft::new(
            vec![GraftNode::new(step("New task"))],
            vec![SentKind::new(kind("learn"), Hue::Gold)],
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();
        let both = Graft::new(
            vec![GraftNode::new(step("Big task"))],
            vec![],
            vec![],
            vec![step("Big task")],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        );

        let shared_hue = Graft::new(
            vec![],
            vec![
                SentKind::new(kind("build"), Hue::Sky),
                SentKind::new(kind("learn"), Hue::Sky),
            ],
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();

        let hue_taken = plan(account(), &john_doe, tree, &taken);
        let hue_shared = plan(account(), &john_doe, tree, &shared_hue);
        let hue_unnamed = plan(account(), &john_doe, tree, &unnamed);
        let hue_unnamed_by_the_batch = plan(account(), &john_doe, tree, &unnamed_beside_a_kind);

        let build = Kind::new(kind("build"), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_hue(Hue::Olive);
        let learn = Kind::new(kind("learn"), RecordStamp::Unstamped)
            .with_ord(FracKey::new(FracKey::FIRST))
            .with_hue(Hue::Gold);
        let legend = vec![build.clone()];
        let legend_of_the_batch = vec![build, learn];
        assert_eq!(
            hue_taken.map(|planned| planned.receipt().unchanged()),
            Err(PlanError::HueTaken {
                row: Some(0),
                hue: Hue::Olive,
                owner: kind("build"),
            })
        );
        assert_eq!(
            hue_shared.map(|planned| planned.receipt().unchanged()),
            Err(PlanError::HueTaken {
                row: Some(1),
                hue: Hue::Sky,
                owner: kind("build"),
            })
        );
        assert_eq!(
            hue_unnamed.map(|planned| planned.receipt().unchanged()),
            Err(PlanError::UnnamedHue {
                steps: vec![Unnamed::new(Some(0), Some(step("New task")))],
                legend,
                legend_of_the_batch: false,
            })
        );
        assert_eq!(
            hue_unnamed_by_the_batch.map(|planned| planned.receipt().unchanged()),
            Err(PlanError::UnnamedHue {
                steps: vec![Unnamed::new(Some(0), Some(step("New task")))],
                legend: legend_of_the_batch,
                legend_of_the_batch: true,
            })
        );
        assert_eq!(
            both,
            Err(PlanError::TombstoneAlsoSent {
                steps: vec![step("Big task")]
            })
        );
    }

    #[test]
    fn repeated_tombstones_count_once_and_take_the_edges_into_and_out_of_their_step() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let deleter = Caller::new(
            AccountId::new("john-doe"),
            &[Grant::Read, Grant::Write, Grant::Delete],
        );
        let graft = Graft::new(
            vec![],
            vec![],
            vec![],
            vec![step("Small task"), step("Small task")],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();

        let planned = plan(account(), &deleter, tree, &graft).unwrap();

        let before = account();
        let roadmap = before.roadmap(tree).unwrap();
        let footprint = planned.receipt().graph().footprint();
        assert_eq!(
            written_edges(&planned),
            [
                ("Big task", "Small task", false),
                ("Small task", "Old task", false)
            ]
        );
        assert_eq!(footprint.tombstoned_steps(), [step("Small task")]);
        assert_eq!(
            (
                footprint.steps_after(roadmap, &graft),
                footprint.edges_after(roadmap, &graft)
            ),
            (1, 0)
        );
    }

    #[test]
    fn a_step_brought_back_without_a_hue_is_unnamed_unless_its_colour_was_written_or_repainted() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let brought_back = |id: &str, kinds: Vec<SentKind>| {
            Graft::new(
                vec![GraftNode::new(step(id))],
                kinds,
                vec![],
                vec![],
                BTreeSet::new(),
                PrerequisiteMode::Merge,
            )
            .unwrap()
        };

        let never_coloured = plan(
            account(),
            &john_doe,
            tree,
            &brought_back("Lost task", vec![]),
        );
        let coloured = plan(
            account(),
            &john_doe,
            tree,
            &brought_back("Old task", vec![]),
        );

        let rest = Kind::new(kind("rest"), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a1"))
            .with_hue(Hue::UNNAMED);
        let mut legend = RoadmapWrites::default();
        legend.add_kind(Write::new(
            rest,
            &[KindRegister::Life, KindRegister::Hue, KindRegister::Ord],
        ));
        let rest_wears_the_unnamed_hue =
            account().with_writes(&Writes::new(tree, legend, OverlayWrites::default()));

        let rehued = brought_back("Lost task", vec![SentKind::new(kind("rest"), Hue::Sky)]);
        let repainted = plan(rest_wears_the_unnamed_hue, &john_doe, tree, &rehued);

        let build = Kind::new(kind("build"), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_hue(Hue::Olive);
        assert_eq!(
            never_coloured.map(|planned| planned.receipt().unchanged()),
            Err(PlanError::UnnamedHue {
                steps: vec![Unnamed::new(Some(0), Some(step("Lost task")))],
                legend: vec![build],
                legend_of_the_batch: false,
            })
        );
        assert_eq!(coloured.map(|planned| written_steps(&planned).len()), Ok(1));
        assert_eq!(
            repainted.as_ref().map(written_steps),
            Ok(vec![(
                "Lost task",
                vec![StepRegister::Life, StepRegister::Color],
                "a1",
                Hue::Sky
            )])
        );
    }

    #[test]
    fn a_graft_names_the_tree_loops_once_a_pointer_it_sets_closes_one() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let opened = TreeId::new("t_0000000000000002").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let graft = Graft::new(
            vec![GraftNode::new(step("Big task")).with_opens(Opens::Tree(opened))],
            vec![],
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();

        let planned = plan(account(), &john_doe, tree, &graft).unwrap();

        let receipt = planned.receipt();
        assert_eq!(
            receipt.graph().diagnostics().tree_loops().entries(),
            [TreeLoop::new(step("Big task"), vec![opened, tree])]
        );
        assert_eq!(
            (receipt.graph().opens_refused(), receipt.unchanged()),
            (&[][..], false)
        );
    }
}
