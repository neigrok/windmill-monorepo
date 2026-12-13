use std::collections::BTreeSet;

use crate::account::Account;
use crate::errors::{PlanError, Unnamed};
use crate::ids::{AccountId, FracKey, KindId, StepId, TreeId};
use crate::intent::{KindRegister, OverlayWrites, Write, Writes};
use crate::reads::diagnostics::{GraphFaults, Listed, PointerDiagnostics, TreeLoop};
use crate::reads::graph::FollowGraph;
use crate::records::{Edge, EdgeKey, Hue, Kind, Life, Step, Visibility};
use crate::roadmap::Roadmap;
use crate::time::RecordStamp;
use crate::values::{KindDescription, KindLabel};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned<R> {
    writes: Writes,
    receipt: R,
}

impl<R> Planned<R> {
    pub fn new(writes: Writes, receipt: R) -> Planned<R> {
        Planned { writes, receipt }
    }

    pub fn writes(&self) -> &Writes {
        &self.writes
    }

    pub fn receipt(&self) -> &R {
        &self.receipt
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grant {
    Read,
    Write,
    Delete,
}

impl Grant {
    pub fn name(self) -> &'static str {
        match self {
            Grant::Read => "read",
            Grant::Write => "write",
            Grant::Delete => "delete",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    account: AccountId,
    grants: BTreeSet<Grant>,
}

impl Caller {
    pub fn new(account: AccountId, grants: &[Grant]) -> Caller {
        Caller {
            account,
            grants: grants.iter().copied().collect(),
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn require(&self, grant: Grant) -> Result<(), PlanError> {
        if self.grants.contains(&grant) {
            return Ok(());
        }

        Err(PlanError::NotGranted { grant })
    }

    pub fn readable_roadmap<'a>(
        &self,
        account: &'a Account,
        tree: TreeId,
    ) -> Result<&'a Roadmap, PlanError> {
        let stood = account.roadmap(tree).filter(|_| account.standing(tree).stands());
        let Some(roadmap) = stood else {
            return Err(PlanError::NoSuchTree { tree });
        };

        let public = roadmap.meta().is_some_and(|meta| meta.reach() == Visibility::Public);
        if !public && self.account != *account.owner() {
            return Err(PlanError::NoSuchTree { tree });
        }

        Ok(roadmap)
    }

    pub fn writable_roadmap<'a>(
        &self,
        account: &'a Account,
        tree: TreeId,
    ) -> Result<&'a Roadmap, PlanError> {
        let roadmap = self.readable_roadmap(account, tree)?;
        if self.account != *account.owner() {
            return Err(PlanError::Forbidden {
                tree,
                owner: account.owner().clone(),
                writer: self.account.clone(),
            });
        }

        Ok(roadmap)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HueChoice {
    color: Option<Hue>,
    kind: Option<KindId>,
}

impl HueChoice {
    pub fn new(color: Option<Hue>, kind: Option<KindId>) -> HueChoice {
        HueChoice { color, kind }
    }

    pub fn color(&self) -> Option<Hue> {
        self.color
    }

    pub fn kind(&self) -> Option<&KindId> {
        self.kind.as_ref()
    }

    pub fn is_empty(&self) -> bool {
        self.color.is_none() && self.kind.is_none()
    }

    pub fn resolved(
        &self,
        legend: &[&Kind],
        held: Option<&Step>,
        row: Option<usize>,
    ) -> Result<Option<Hue>, PlanError> {
        let Some(kind) = &self.kind else {
            return Ok(self.color);
        };
        let Some(worn) = legend.iter().find(|held_kind| held_kind.id() == kind) else {
            return Err(PlanError::UnknownKind {
                row,
                kind: kind.clone(),
                legend: legend.iter().map(|held_kind| held_kind.id().clone()).collect(),
            });
        };

        let mismatched = self
            .color
            .filter(|&color| color != worn.hue())
            .filter(|&color| held.is_none_or(|step| step.color() != color));
        if let Some(color) = mismatched {
            return Err(PlanError::HueMismatch {
                row,
                kind: kind.clone(),
                hue: worn.hue(),
                color,
            });
        }

        Ok(Some(worn.hue()))
    }

    pub fn refuse_unnamed(
        legend: &[&Kind],
        unnamed: Vec<Unnamed>,
        legend_of_the_batch: bool,
    ) -> Result<(), PlanError> {
        let unnamed_hue_worn = legend.iter().any(|kind| kind.hue() == Hue::UNNAMED);
        if unnamed.is_empty() || legend.is_empty() || unnamed_hue_worn {
            return Ok(());
        }

        Err(PlanError::UnnamedHue {
            steps: unnamed,
            legend: legend.iter().map(|&kind| kind.clone()).collect(),
            legend_of_the_batch,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentKind {
    kind: KindId,
    hue: Hue,
    label: Option<KindLabel>,
    description: Option<KindDescription>,
}

impl SentKind {
    pub fn new(kind: KindId, hue: Hue) -> SentKind {
        SentKind {
            kind,
            hue,
            label: None,
            description: None,
        }
    }

    pub fn with_label(self, label: KindLabel) -> SentKind {
        SentKind {
            label: Some(label),
            ..self
        }
    }

    pub fn with_description(self, description: KindDescription) -> SentKind {
        SentKind {
            description: Some(description),
            ..self
        }
    }

    pub fn without_empty_texts(&self) -> SentKind {
        SentKind {
            kind: self.kind.clone(),
            hue: self.hue,
            label: self.label.clone().filter(|label| !label.as_str().is_empty()),
            description: self
                .description
                .clone()
                .filter(|description| !description.as_str().is_empty()),
        }
    }

    pub fn kind(&self) -> &KindId {
        &self.kind
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn label(&self) -> Option<&KindLabel> {
        self.label.as_ref()
    }

    pub fn description(&self) -> Option<&KindDescription> {
        self.description.as_ref()
    }

    pub fn kind_write(
        &self,
        held: Option<&Kind>,
        new_ord: Option<&FracKey>,
    ) -> Option<Write<Kind>> {
        let mut registers = Vec::new();
        let mut written = match held {
            Some(held) => held.clone(),
            None => Kind::new(
                self.kind.clone(),
                RecordStamp::Unstamped,
                FracKey::new(FracKey::FIRST),
            ),
        };

        if let Some(ord) = new_ord {
            written = written.with_ord(ord.clone());
            registers.push(KindRegister::Ord);
        }
        if !held.is_some_and(Life::present) {
            written = written.with_present(true);
            registers.push(KindRegister::Life);
        }
        if held.is_none_or(|kind| kind.hue() != self.hue) {
            written = written.with_hue(self.hue);
            registers.push(KindRegister::Hue);
        }
        let label = self.label.as_ref();
        if let Some(label) =
            label.filter(|label| held.is_none_or(|kind| kind.label() != label.as_str()))
        {
            written = written.with_label(label.as_str().to_owned());
            registers.push(KindRegister::Label);
        }
        let description = self.description.as_ref();
        if let Some(description) = description.filter(|description| {
            held.is_none_or(|kind| kind.description() != description.as_str())
        }) {
            written = written.with_description(description.as_str().to_owned());
            registers.push(KindRegister::Description);
        }

        if registers.is_empty() {
            return None;
        }
        Some(Write::new(written, &registers))
    }

    pub fn landed_on(&self, kind: Kind) -> Kind {
        let kind = kind.with_present(true).with_hue(self.hue);
        let kind = match &self.label {
            Some(label) => kind.with_label(label.as_str().to_owned()),
            None => kind,
        };

        match &self.description {
            Some(description) => kind.with_description(description.as_str().to_owned()),
            None => kind,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphProblems {
    cycles: Vec<Vec<StepId>>,
    missing_edges: Vec<Edge>,
    self_edges: Vec<Edge>,
}

impl GraphProblems {
    pub fn new(roadmap: &Roadmap) -> GraphProblems {
        let graph = FollowGraph::new(roadmap, &[]);
        let faults = GraphFaults::new(&graph);

        let cycles = faults
            .cycles()
            .entries()
            .iter()
            .map(|cycle| cycle.named().iter().map(|&step| step.clone()).collect())
            .collect();
        let missing_edges =
            faults.missing_edges().entries().iter().map(|&edge| edge.clone()).collect();
        let self_edges = faults.self_edges().entries().iter().map(|&edge| edge.clone()).collect();

        GraphProblems {
            cycles,
            missing_edges,
            self_edges,
        }
    }

    pub fn introduced_since(self, before: &GraphProblems) -> GraphProblems {
        let cycles_before: BTreeSet<&Vec<StepId>> = before.cycles.iter().collect();
        let missing_before: BTreeSet<EdgeKey> =
            before.missing_edges.iter().map(Edge::key).collect();
        let self_edges_before: BTreeSet<&StepId> =
            before.self_edges.iter().map(Edge::from).collect();

        let cycles =
            self.cycles.into_iter().filter(|cycle| !cycles_before.contains(cycle)).collect();
        let missing_edges = self
            .missing_edges
            .into_iter()
            .filter(|edge| !missing_before.contains(&edge.key()))
            .collect();
        let self_edges = self
            .self_edges
            .into_iter()
            .filter(|edge| !self_edges_before.contains(edge.from()))
            .collect();

        GraphProblems {
            cycles,
            missing_edges,
            self_edges,
        }
    }

    pub fn cycles(&self) -> &[Vec<StepId>] {
        &self.cycles
    }

    pub fn missing_edges(&self) -> &[Edge] {
        &self.missing_edges
    }

    pub fn self_edges(&self) -> &[Edge] {
        &self.self_edges
    }

    pub fn is_clean(&self) -> bool {
        self.cycles.is_empty() && self.missing_edges.is_empty() && self.self_edges.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Introduced {
    problems: GraphProblems,
    tree_loops: Listed<TreeLoop>,
    clean: bool,
}

impl Introduced {
    pub fn new(before: &GraphProblems, after: &Account, tree: TreeId) -> Introduced {
        let problems = after.roadmap(tree).map_or_else(GraphProblems::default, GraphProblems::new);
        let clean = problems.is_clean();

        Introduced {
            problems: problems.introduced_since(before),
            tree_loops: Listed::new(Vec::new()),
            clean,
        }
    }

    pub fn with_tree_loops(self, after: &Account, tree: TreeId, writes: &Writes) -> Introduced {
        let pointers_set = writes.overlay(tree).is_some_and(OverlayWrites::sets_pointers);
        if !pointers_set {
            return self;
        }

        Introduced {
            tree_loops: PointerDiagnostics::new(after, tree).tree_loops().clone(),
            ..self
        }
    }

    pub fn problems(&self) -> &GraphProblems {
        &self.problems
    }

    pub fn tree_loops(&self) -> &Listed<TreeLoop> {
        &self.tree_loops
    }

    pub fn clean(&self) -> bool {
        self.clean
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::FracKey;
    use crate::plans::change_edges::{self, EdgeChanges};
    use crate::plans::create_node::{self, NewNode};
    use crate::plans::delete_node::{self, Deletion};
    use crate::plans::import_subgraph::{self, Graft, GraftNode, PrerequisiteMode};
    use crate::plans::update_kind::{self, KindEdit};
    use crate::plans::update_nodes::{self, NodeEdit, NodeEdits};
    use crate::plans::{add_kind, remove_kind};
    use crate::records::{Meta, Tree};
    use crate::time::RecordStamp;
    use crate::values::StepLabel;

    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn kind(id: &str, hue: Hue) -> Kind {
        Kind::new(
            KindId::new(id).unwrap(),
            RecordStamp::Unstamped,
            FracKey::new("a0"),
        )
        .with_hue(hue)
    }

    fn jane_does_private_tree() -> Account {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let steps = ["Big task", "Small task"]
            .map(|id| Step::new(step(id), RecordStamp::Unstamped, FracKey::new("a0")))
            .to_vec();
        let kinds = vec![kind("build", Hue::Olive)];
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmap = Roadmap::new(tree, meta, steps, vec![], kinds, vec![], vec![]).unwrap();

        Account::new(
            AccountId::new("jane-doe"),
            vec![Tree::new(tree, None)],
            vec![roadmap],
        )
        .unwrap()
    }

    fn every_plan(caller: &Caller, tree: TreeId) -> Vec<Result<(), PlanError>> {
        let build = KindId::new("build").unwrap();
        let edits = NodeEdits::new(vec![
            NodeEdit::new(step("Big task")).with_label(StepLabel::new("Bigger").unwrap()),
        ])
        .unwrap();
        let changes = EdgeChanges::new(
            vec![EdgeKey::new(step("Big task"), step("Small task"))],
            vec![],
        )
        .unwrap();
        let new_node = NewNode::new(StepLabel::new("New task").unwrap());
        let new_kind = SentKind::new(KindId::new("learn").unwrap(), Hue::Gold);
        let kind_edit = KindEdit::new(
            build.clone(),
            Some(KindLabel::new("Build").unwrap()),
            None,
            None,
        )
        .unwrap();
        let graft = Graft::new(
            vec![GraftNode::new(step("New task"))],
            vec![],
            vec![],
            vec![],
            BTreeSet::new(),
            PrerequisiteMode::Merge,
        )
        .unwrap();
        let deletion = Deletion::new(vec![step("Big task")], BTreeSet::new(), false).unwrap();

        let account = jane_does_private_tree;
        vec![
            update_nodes::plan(account(), caller, tree, &edits).map(|_| ()),
            change_edges::plan(account(), caller, tree, &changes).map(|_| ()),
            create_node::plan(account(), caller, tree, &new_node).map(|_| ()),
            add_kind::plan(account(), caller, tree, &new_kind).map(|_| ()),
            update_kind::plan(account(), caller, tree, &kind_edit).map(|_| ()),
            import_subgraph::plan(account(), caller, tree, &graft).map(|_| ()),
            delete_node::plan(account(), caller, tree, &deletion).map(|_| ()),
            remove_kind::plan(account(), caller, tree, &build).map(|_| ()),
        ]
    }

    #[test]
    fn every_plan_asks_for_its_grant_before_it_reads_the_tree() {
        let absent = TreeId::new("t_0000000000000009").unwrap();
        let reader = Caller::new(AccountId::new("jane-doe"), &[Grant::Read]);

        let answered = every_plan(&reader, absent);

        let write = Err(PlanError::NotGranted {
            grant: Grant::Write,
        });
        let delete = Err(PlanError::NotGranted {
            grant: Grant::Delete,
        });
        assert_eq!(
            answered,
            [
                write.clone(),
                write.clone(),
                write.clone(),
                write.clone(),
                write.clone(),
                write,
                delete.clone(),
                delete,
            ]
        );
    }

    #[test]
    fn every_plan_answers_no_such_tree_for_a_private_tree_of_another_and_for_an_absent_tree() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let absent = TreeId::new("t_0000000000000009").unwrap();
        let john_doe = Caller::new(
            AccountId::new("john-doe"),
            &[Grant::Read, Grant::Write, Grant::Delete],
        );
        let jane_doe = Caller::new(
            AccountId::new("jane-doe"),
            &[Grant::Read, Grant::Write, Grant::Delete],
        );

        let private = every_plan(&john_doe, tree);
        let missing = every_plan(&jane_doe, absent);

        assert_eq!(private, vec![Err(PlanError::NoSuchTree { tree }); 8]);
        assert_eq!(
            missing,
            vec![Err(PlanError::NoSuchTree { tree: absent }); 8]
        );
    }

    #[test]
    fn a_kind_choice_lands_the_hue_its_kind_wears_and_forgives_a_colour_the_step_already_wears() {
        let build = kind("build", Hue::Olive);
        let gold_step = Step::new(step("Big task"), RecordStamp::Unstamped, FracKey::new("a0"))
            .with_color(Hue::Gold);
        let choice = HueChoice::new(Some(Hue::Gold), Some(build.id().clone()));

        let held = choice.resolved(&[&build], Some(&gold_step), Some(0));
        let new = choice.resolved(&[&build], None, Some(0));

        assert_eq!(held, Ok(Some(Hue::Olive)));
        assert_eq!(
            new,
            Err(PlanError::HueMismatch {
                row: Some(0),
                kind: build.id().clone(),
                hue: Hue::Olive,
                color: Hue::Gold,
            })
        );
    }

    #[test]
    fn a_step_without_a_hue_is_refused_only_beside_a_legend_that_leaves_the_unnamed_hue_unworn() {
        let build = kind("build", Hue::Olive);
        let rest = kind("rest", Hue::UNNAMED);
        let unnamed = || vec![Unnamed::new(Some(0), Some(step("New task")))];

        let without_legend = HueChoice::refuse_unnamed(&[], unnamed(), false);
        let unworn = HueChoice::refuse_unnamed(&[&build], unnamed(), false);
        let worn = HueChoice::refuse_unnamed(&[&build, &rest], unnamed(), false);

        assert_eq!(without_legend, Ok(()));
        assert_eq!(
            unworn,
            Err(PlanError::UnnamedHue {
                steps: unnamed(),
                legend: vec![build.clone()],
                legend_of_the_batch: false,
            })
        );
        assert_eq!(worn, Ok(()));
    }

    #[test]
    fn problems_introduced_are_the_cycles_the_tree_did_not_hold_before() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let steps: Vec<Step> = ["A task", "B task", "C task", "D task"]
            .map(|id| Step::new(step(id), RecordStamp::Unstamped, FracKey::new("a0")))
            .to_vec();
        let edges = |pairs: &[(&str, &str)]| {
            pairs.iter().map(|&(from, to)| Edge::new(step(from), step(to))).collect()
        };
        let known = [("A task", "B task"), ("B task", "A task")];
        let grown = [
            ("A task", "B task"),
            ("B task", "A task"),
            ("C task", "D task"),
            ("D task", "C task"),
        ];
        let before = Roadmap::new(
            tree,
            None,
            steps.clone(),
            edges(&known),
            vec![],
            vec![],
            vec![],
        )
        .unwrap();
        let after = Roadmap::new(tree, None, steps, edges(&grown), vec![], vec![], vec![]).unwrap();

        let introduced = GraphProblems::new(&after).introduced_since(&GraphProblems::new(&before));

        assert_eq!(introduced.cycles(), [vec![step("C task"), step("D task")]]);
    }
}
