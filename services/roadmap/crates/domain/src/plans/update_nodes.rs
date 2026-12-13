use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::account::Account;
use crate::errors::{LinksMode, PlanError, RowList};
use crate::ids::{StepId, TreeId};
use crate::intent::{OverlayWrites, RoadmapWrites, StepRegister, Write, Writes};
use crate::plans::marks::{self, AbsentSteps, MarkRequest, MarksAnswered, PlannedMarks};
use crate::plans::planned::{Caller, Grant, GraphProblems, HueChoice, Introduced, Planned};
use crate::plans::pointers::{Opens, SentPointer, SentPointers};
use crate::records::{Kind, Life, MarkStatus, Step};
use crate::roadmap::Roadmap;
use crate::values::{Links, StepDescription, StepIcon, StepLabel};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DescriptionEdit {
    Replace(StepDescription),
    Append(StepDescription),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinksEdit {
    Replace(Links),
    Add(Links),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeEdit {
    step: StepId,
    label: Option<StepLabel>,
    icon: Option<StepIcon>,
    hue: HueChoice,
    description: Option<DescriptionEdit>,
    links: Option<LinksEdit>,
    opens: Option<Opens>,
    mark: Option<MarkRequest>,
}

impl NodeEdit {
    pub fn new(step: StepId) -> NodeEdit {
        NodeEdit {
            step,
            label: None,
            icon: None,
            hue: HueChoice::default(),
            description: None,
            links: None,
            opens: None,
            mark: None,
        }
    }

    pub fn with_label(self, label: StepLabel) -> NodeEdit {
        NodeEdit {
            label: Some(label),
            ..self
        }
    }

    pub fn with_icon(self, icon: StepIcon) -> NodeEdit {
        NodeEdit {
            icon: Some(icon),
            ..self
        }
    }

    pub fn with_hue(self, hue: HueChoice) -> NodeEdit {
        NodeEdit { hue, ..self }
    }

    pub fn with_description(self, description: DescriptionEdit) -> NodeEdit {
        NodeEdit {
            description: Some(description),
            ..self
        }
    }

    pub fn with_links(self, links: LinksEdit) -> NodeEdit {
        NodeEdit {
            links: Some(links),
            ..self
        }
    }

    pub fn with_opens(self, opens: Opens) -> NodeEdit {
        NodeEdit {
            opens: Some(opens),
            ..self
        }
    }

    pub fn with_mark(self, status: MarkStatus, out_of_order: bool) -> Result<NodeEdit, PlanError> {
        let mark = MarkRequest::new(self.step.clone(), status, out_of_order)?;

        Ok(NodeEdit {
            mark: Some(mark),
            ..self
        })
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn opens(&self) -> Option<Opens> {
        self.opens
    }

    pub fn mark(&self) -> Option<&MarkRequest> {
        self.mark.as_ref()
    }

    pub fn adds_no_link(&self) -> bool {
        matches!(&self.links, Some(LinksEdit::Add(links)) if links.links().is_empty())
    }

    pub fn edits_the_tree(&self) -> bool {
        self.label.is_some()
            || self.icon.is_some()
            || !self.hue.is_empty()
            || self.description.is_some()
            || self.links.is_some()
            || self.opens.is_some()
    }

    pub fn step_write(
        &self,
        row: usize,
        held: &Step,
        legend: &[&Kind],
    ) -> Result<Option<Write<Step>>, PlanError> {
        let color = self.hue.resolved(legend, Some(held), Some(row))?;
        let links = match &self.links {
            None => None,
            Some(LinksEdit::Replace(links)) => Some(links.clone().shown(held.links()).map_err(
                |error| PlanError::Links {
                    row: Some(row),
                    mode: LinksMode::Replace,
                    error,
                },
            )?),
            Some(LinksEdit::Add(links)) => Some(links.clone().added_to(held.links()).map_err(
                |error| PlanError::Links {
                    row: Some(row),
                    mode: LinksMode::Add,
                    error,
                },
            )?),
        };
        let description = match &self.description {
            None => None,
            Some(DescriptionEdit::Replace(description)) => Some(description.clone()),
            Some(DescriptionEdit::Append(appended)) => Some(
                appended
                    .appended_to(held.description())
                    .map_err(|error| PlanError::Description { row, error })?,
            ),
        };

        let mut written = held.clone();
        let mut registers = Vec::new();
        if let Some(label) = self.label.as_ref().filter(|label| label.as_str() != held.label()) {
            written = written.with_label(label.as_str().to_owned());
            registers.push(StepRegister::Label);
        }
        if let Some(icon) = self.icon.as_ref().filter(|icon| icon.as_str() != held.icon()) {
            written = written.with_icon(icon.as_str().to_owned());
            registers.push(StepRegister::Icon);
        }
        if let Some(color) = color.filter(|&color| color != held.color()) {
            written = written.with_color(color);
            registers.push(StepRegister::Color);
        }
        if let Some(description) =
            description.filter(|description| description.as_str() != held.description())
        {
            written = written.with_description(description.as_str().to_owned());
            registers.push(StepRegister::Description);
        }
        if let Some(links) = links.filter(|links| links.links() != held.links()) {
            written = written.with_links(links.links().to_vec());
            registers.push(StepRegister::Links);
        }
        if registers.is_empty() {
            return Ok(None);
        }

        Ok(Some(Write::new(written, &registers)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeEdits {
    edits: Vec<NodeEdit>,
}

impl NodeEdits {
    pub const MAX_ROWS: usize = 200;

    pub fn new(edits: Vec<NodeEdit>) -> Result<NodeEdits, PlanError> {
        if edits.is_empty() || edits.len() > NodeEdits::MAX_ROWS {
            return Err(PlanError::RowCount {
                list: RowList::Updates,
                rows: edits.len(),
                max_rows: NodeEdits::MAX_ROWS,
            });
        }

        let mut rows_by_step: BTreeMap<&StepId, usize> = BTreeMap::new();
        for (row, edit) in edits.iter().enumerate() {
            match rows_by_step.entry(edit.step()) {
                Entry::Occupied(first) => {
                    return Err(PlanError::RepeatedStep {
                        list: RowList::Updates,
                        row,
                        step: edit.step().clone(),
                        first_row: *first.get(),
                    });
                }
                Entry::Vacant(vacant) => {
                    vacant.insert(row);
                }
            }

            if edit.adds_no_link() {
                return Err(PlanError::NoLinksAdded { row });
            }
            if !edit.edits_the_tree() && edit.mark().is_none() {
                return Err(PlanError::RowSetsNothing {
                    row,
                    step: edit.step().clone(),
                });
            }
        }

        Ok(NodeEdits { edits })
    }

    pub fn edits(&self) -> &[NodeEdit] {
        &self.edits
    }

    pub fn held_steps<'a>(&self, roadmap: &'a Roadmap) -> Result<Vec<&'a Step>, PlanError> {
        let mut held_steps = Vec::with_capacity(self.edits.len());
        let mut absent = Vec::new();
        for edit in &self.edits {
            match roadmap.step(edit.step()).filter(|held| held.present()) {
                Some(held) => held_steps.push(held),
                None => absent.push(edit.step().clone()),
            }
        }
        if !absent.is_empty() {
            return Err(PlanError::UnknownSteps {
                tree: roadmap.tree(),
                steps: absent,
            });
        }

        Ok(held_steps)
    }

    pub fn marks(&self) -> Vec<MarkRequest> {
        self.edits.iter().filter_map(NodeEdit::mark).cloned().collect()
    }

    pub fn edit_the_tree(&self) -> bool {
        self.edits.iter().any(NodeEdit::edits_the_tree)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodesEdited {
    changed: Vec<StepId>,
    unchanged: Vec<StepId>,
    opens_refused: Vec<StepId>,
    diagnostics: Introduced,
}

impl NodesEdited {
    pub fn new(
        changed: Vec<StepId>,
        unchanged: Vec<StepId>,
        opens_refused: Vec<StepId>,
        diagnostics: Introduced,
    ) -> NodesEdited {
        NodesEdited {
            changed,
            unchanged,
            opens_refused,
            diagnostics,
        }
    }

    pub fn changed(&self) -> &[StepId] {
        &self.changed
    }

    pub fn unchanged(&self) -> &[StepId] {
        &self.unchanged
    }

    pub fn opens_refused(&self) -> &[StepId] {
        &self.opens_refused
    }

    pub fn diagnostics(&self) -> &Introduced {
        &self.diagnostics
    }

    pub fn lands_nothing(&self) -> bool {
        self.changed.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodesUpdated {
    edited: Option<NodesEdited>,
    marks: Option<MarksAnswered>,
    unchanged: bool,
}

impl NodesUpdated {
    pub fn new(
        edited: Option<NodesEdited>,
        marks: Option<MarksAnswered>,
        unchanged: bool,
    ) -> NodesUpdated {
        NodesUpdated {
            edited,
            marks,
            unchanged,
        }
    }

    pub fn edited(&self) -> Option<&NodesEdited> {
        self.edited.as_ref()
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
    edits: &NodeEdits,
) -> Result<Planned<NodesUpdated>, PlanError> {
    caller.require(Grant::Write)?;

    let requests = edits.marks();
    if !edits.edit_the_tree() {
        let planned_marks =
            PlannedMarks::new(&account, caller, tree, &requests, AbsentSteps::Refused)?;
        let writes = Writes::new(tree, RoadmapWrites::default(), planned_marks.overlay());

        let after = account.with_writes(&writes);
        let roadmap = caller.readable_roadmap(&after, tree)?;
        let answered = planned_marks.answered(&after, roadmap);

        let unchanged = marks::unchanged(None, Some(&answered));
        let updated = NodesUpdated::new(None, Some(answered), unchanged);
        return Ok(Planned::new(writes, updated));
    }

    let roadmap = caller.writable_roadmap(&account, tree)?;
    let held_steps = edits.held_steps(roadmap)?;

    let legend = roadmap.present_kinds();
    let mut roadmap_writes = RoadmapWrites::default();
    let mut sent_pointers = SentPointers::default();
    for (row, (edit, held)) in edits.edits().iter().zip(held_steps).enumerate() {
        if let Some(write) = edit.step_write(row, held, &legend)? {
            roadmap_writes.add_step(write);
        }
        if let Some(opens) = edit.opens() {
            sent_pointers.add(SentPointer::new(Some(row), edit.step().clone(), opens));
        }
    }

    sent_pointers.refuse_foreign(&account, tree)?;
    let opens_refused = sent_pointers.refused(&account, tree);

    let mut overlay = OverlayWrites::default();
    for pointer in sent_pointers.pointer_writes(&account, tree) {
        overlay.add_pointer(pointer);
    }

    let (changed_steps, unchanged_steps): (Vec<StepId>, Vec<StepId>) = edits
        .edits()
        .iter()
        .filter(|edit| edit.edits_the_tree())
        .map(|edit| edit.step().clone())
        .partition(|step| {
            roadmap_writes.steps().get(step).is_some() || overlay.pointers().get(step).is_some()
        });

    let before = GraphProblems::new(roadmap);
    let tree_writes = Writes::new(tree, roadmap_writes, overlay);
    let after = account.with_writes(&tree_writes);
    let diagnostics =
        Introduced::new(&before, &after, tree).with_tree_loops(&after, tree, &tree_writes);
    let edited = NodesEdited::new(changed_steps, unchanged_steps, opens_refused, diagnostics);
    if requests.is_empty() {
        let unchanged = marks::unchanged(Some(&tree_writes), None);
        let updated = NodesUpdated::new(Some(edited), None, unchanged);
        return Ok(Planned::new(tree_writes, updated));
    }

    let planned_marks = PlannedMarks::new(&after, caller, tree, &requests, AbsentSteps::Refused)?;
    let mark_writes = Writes::new(tree, RoadmapWrites::default(), planned_marks.overlay());
    let after = after.with_writes(&mark_writes);
    let roadmap = caller.readable_roadmap(&after, tree)?;
    let answered = planned_marks.answered(&after, roadmap);

    let unchanged = marks::unchanged(Some(&tree_writes), Some(&answered));
    let updated = NodesUpdated::new(Some(edited), Some(answered), unchanged);
    Ok(Planned::new(tree_writes.merge(mark_writes), updated))
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, FracKey, KindId};
    use crate::plans::marks::MarkAnswer;
    use crate::reads::diagnostics::TreeLoop;
    use crate::records::{Branch, Edge, Hue, Meta, Parent, Pointer, Tree, Visibility};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;

    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn account(owner: &str, opened: Option<TreeId>) -> Account {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000003").unwrap();
        let steps = vec![
            Step::new(step("Big task"), RecordStamp::Unstamped, FracKey::new("a0"))
                .with_label("Big".to_owned())
                .with_icon("star".to_owned())
                .with_description("First the big task.".to_owned()),
            Step::new(
                step("Small task"),
                RecordStamp::Unstamped,
                FracKey::new("a1"),
            )
            .with_label("Small".to_owned()),
            Step::new(
                step("Gone task"),
                RecordStamp::Unstamped,
                FracKey::new("a2"),
            )
            .with_present(false),
            Step::new(
                step("Last task"),
                RecordStamp::Unstamped,
                FracKey::new("a3"),
            )
            .with_label("Last".to_owned())
            .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped))),
        ];
        let kinds = vec![
            Kind::new(
                KindId::new("build").unwrap(),
                RecordStamp::Unstamped,
                FracKey::new("a0"),
            )
            .with_hue(Hue::Olive),
        ];
        let edges = vec![Edge::new(step("Big task"), step("Small task"))];
        let meta = Meta::new("Original".to_owned()).with_reach(Visibility::Public);
        let roadmap = Roadmap::new(tree, Some(meta), steps, edges, kinds, vec![], vec![]).unwrap();
        let subtree_meta = Some(Meta::new("Subtree".to_owned()));
        let subtree_roadmap = Roadmap::new(
            subtree,
            subtree_meta,
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .unwrap();
        let mut trees = vec![
            Tree::new(tree, None),
            Tree::new(subtree, Some(Parent::new(tree, step("Last task")))),
        ];
        let mut roadmaps = vec![roadmap, subtree_roadmap];

        if let Some(opened) = opened {
            let meta = Some(Meta::new("Opened".to_owned()));
            let opened_roadmap =
                Roadmap::new(opened, meta, vec![], vec![], vec![], vec![], vec![]).unwrap();
            trees.push(Tree::new(opened, None));
            roadmaps.push(opened_roadmap);
        }

        Account::new(AccountId::new(owner), trees, roadmaps).unwrap()
    }

    #[test]
    fn an_edit_writes_only_the_fields_that_differ_and_names_the_steps_it_changed() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let appended = StepDescription::new("Then the small task.").unwrap();
        let edits = NodeEdits::new(vec![
            NodeEdit::new(step("Big task"))
                .with_label(StepLabel::new("Bigger").unwrap())
                .with_icon(StepIcon::new("").unwrap())
                .with_hue(HueChoice::new(None, Some(KindId::new("build").unwrap())))
                .with_description(DescriptionEdit::Append(appended)),
            NodeEdit::new(step("Small task")).with_label(StepLabel::new("Small").unwrap()),
        ])
        .unwrap();

        let planned = plan(account("john-doe", None), &john_doe, tree, &edits).unwrap();

        let written: Vec<(&str, Vec<StepRegister>, [&str; 3], Hue)> = planned
            .writes()
            .roadmap(tree)
            .unwrap()
            .steps()
            .writes()
            .into_iter()
            .map(|write| {
                let step = write.record();
                let registers = write.registers().iter().copied().collect();
                let texts = [step.label(), step.icon(), step.description()];
                (step.id().as_str(), registers, texts, step.color())
            })
            .collect();
        let edited = planned.receipt().edited().unwrap();
        assert_eq!(
            written,
            [(
                "Big task",
                vec![
                    StepRegister::Label,
                    StepRegister::Icon,
                    StepRegister::Color,
                    StepRegister::Description
                ],
                ["Bigger", "", "First the big task.\n\nThen the small task."],
                Hue::Olive,
            )]
        );
        assert_eq!(edited.changed(), [step("Big task")]);
        assert_eq!(edited.unchanged(), [step("Small task")]);
        assert_eq!(
            (planned.receipt().marks(), planned.receipt().unchanged()),
            (None, false)
        );
    }

    #[test]
    fn an_edit_batch_is_refused_row_by_row_for_what_it_alone_decides_and_whole_for_absent_steps() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let renamed = |id: &str| NodeEdit::new(step(id)).with_label(StepLabel::new("Big").unwrap());

        let repeated = NodeEdits::new(vec![renamed("Big task"), renamed("Big task")]);
        let empty_row =
            NodeEdits::new(vec![renamed("Big task"), NodeEdit::new(step("Small task"))]);
        let no_links = NodeEdits::new(vec![
            renamed("Big task"),
            NodeEdit::new(step("Small task"))
                .with_links(LinksEdit::Add(Links::new(vec![]).unwrap())),
        ]);
        let unfinished_skip =
            NodeEdit::new(step("Small task")).with_mark(MarkStatus::Unmarked, true);
        let unknown_kind = NodeEdits::new(vec![
            NodeEdit::new(step("Big task")).with_mark(MarkStatus::Complete, false).unwrap(),
            NodeEdit::new(step("Small task"))
                .with_hue(HueChoice::new(None, Some(KindId::new("learn").unwrap()))),
        ])
        .map(|edits| plan(account("john-doe", None), &john_doe, tree, &edits));
        let absent = NodeEdits::new(vec![
            renamed("Nowhere"),
            renamed("Big task"),
            renamed("Gone task"),
        ])
        .map(|edits| plan(account("john-doe", None), &john_doe, tree, &edits));

        assert_eq!(
            repeated,
            Err(PlanError::RepeatedStep {
                list: RowList::Updates,
                row: 1,
                step: step("Big task"),
                first_row: 0,
            })
        );
        assert_eq!(
            empty_row,
            Err(PlanError::RowSetsNothing {
                row: 1,
                step: step("Small task"),
            })
        );
        assert_eq!(no_links, Err(PlanError::NoLinksAdded { row: 1 }));
        assert_eq!(
            unfinished_skip,
            Err(PlanError::OutOfOrderUnmarked {
                step: step("Small task"),
            })
        );
        assert_eq!(
            unknown_kind,
            Ok(Err(PlanError::UnknownKind {
                row: Some(1),
                kind: KindId::new("learn").unwrap(),
                legend: vec![KindId::new("build").unwrap()],
            }))
        );
        assert_eq!(
            absent,
            Ok(Err(PlanError::UnknownSteps {
                tree,
                steps: vec![step("Nowhere"), step("Gone task")],
            }))
        );
    }

    #[test]
    fn a_reader_marks_a_public_tree_and_hears_the_prerequisites_unmet_but_edits_nothing_else() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let read_only = Caller::new(AccountId::new("john-doe"), &[Grant::Read]);
        let marked = NodeEdits::new(vec![
            NodeEdit::new(step("Small task")).with_mark(MarkStatus::Complete, false).unwrap(),
        ])
        .unwrap();
        let renamed = NodeEdits::new(vec![
            NodeEdit::new(step("Small task")).with_label(StepLabel::new("Smaller").unwrap()),
        ])
        .unwrap();

        let planned = plan(account("jane-doe", None), &john_doe, tree, &marked).unwrap();
        let refused = plan(account("jane-doe", None), &john_doe, tree, &renamed);
        let ungranted = plan(account("jane-doe", None), &read_only, tree, &marked);

        let written: Vec<(&str, MarkStatus)> = planned
            .writes()
            .overlay(tree)
            .unwrap()
            .marks()
            .writes()
            .into_iter()
            .map(|write| (write.record().step().as_str(), write.record().status()))
            .collect();
        assert_eq!(written, [("Small task", MarkStatus::Complete)]);
        assert_eq!(planned.writes().roadmap(tree), None);
        assert_eq!(
            planned.receipt().marks().map(MarksAnswered::rows),
            Some(
                &[MarkAnswer::Marked {
                    step: step("Small task"),
                    status: MarkStatus::Complete,
                    prerequisites_met: false,
                    acknowledged: false,
                    unchanged: false,
                }][..]
            )
        );
        assert_eq!(
            refused,
            Err(PlanError::Forbidden {
                tree,
                owner: AccountId::new("jane-doe"),
                writer: AccountId::new("john-doe"),
            })
        );
        assert_eq!(
            ungranted,
            Err(PlanError::NotGranted {
                grant: Grant::Write
            })
        );
    }

    #[test]
    fn a_mark_is_unchanged_only_while_its_status_and_its_out_of_order_flag_are_both_held() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let marked = |out_of_order: bool| {
            NodeEdits::new(vec![
                NodeEdit::new(step("Small task"))
                    .with_mark(MarkStatus::Complete, out_of_order)
                    .unwrap(),
            ])
            .unwrap()
        };
        let first = plan(account("john-doe", None), &john_doe, tree, &marked(false)).unwrap();
        let marked_account = || account("john-doe", None).with_writes(first.writes());

        let again = plan(marked_account(), &john_doe, tree, &marked(false)).unwrap();
        let acknowledged = plan(marked_account(), &john_doe, tree, &marked(true)).unwrap();

        let answered = [&again, &acknowledged].map(|planned| {
            let receipt = planned.receipt();
            let changed = receipt.marks().map(MarksAnswered::changed);
            (changed, receipt.unchanged())
        });
        assert_eq!(answered, [(Some(false), true), (Some(true), false)]);
    }

    #[test]
    fn marks_alone_refuse_the_call_for_an_absent_or_deleted_step_even_beside_a_step_that_opens_a_tree()
     {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let marked =
            |id: &str| NodeEdit::new(step(id)).with_mark(MarkStatus::Complete, false).unwrap();
        let with_absent = NodeEdits::new(vec![
            marked("Last task"),
            marked("Nowhere"),
            marked("Gone task"),
        ])
        .unwrap();
        let opener_alone = NodeEdits::new(vec![marked("Last task")]).unwrap();

        let refused = plan(account("john-doe", None), &john_doe, tree, &with_absent);
        let planned = plan(account("john-doe", None), &john_doe, tree, &opener_alone).unwrap();

        assert_eq!(
            refused,
            Err(PlanError::UnknownSteps {
                tree,
                steps: vec![step("Nowhere"), step("Gone task")],
            })
        );
        let receipt = planned.receipt();
        let refusals: Vec<&str> = receipt
            .marks()
            .unwrap()
            .rows()
            .iter()
            .map(|row| match row {
                MarkAnswer::Refused { refusal, .. } => refusal.code(),
                MarkAnswer::Marked { .. } => "marked",
            })
            .collect();
        assert_eq!(planned.writes(), &Writes::default());
        assert_eq!(refusals, ["opens-a-tree"]);
        assert_eq!(
            (
                receipt.marks().map(MarksAnswered::came_to_a_refusal),
                receipt.unchanged()
            ),
            (Some(true), true)
        );
    }

    #[test]
    fn a_mark_on_a_step_that_opens_a_tree_is_refused_by_row_while_the_rest_land() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let opened = TreeId::new("t_0000000000000002").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let edits = NodeEdits::new(vec![
            NodeEdit::new(step("Big task"))
                .with_opens(Opens::Tree(opened))
                .with_mark(MarkStatus::Complete, false)
                .unwrap(),
            NodeEdit::new(step("Small task")).with_mark(MarkStatus::Complete, true).unwrap(),
        ])
        .unwrap();

        let planned = plan(account("john-doe", Some(opened)), &john_doe, root, &edits).unwrap();

        let pointers: Vec<(&str, TreeId)> = planned
            .writes()
            .overlay(root)
            .unwrap()
            .pointers()
            .writes()
            .into_iter()
            .map(|write| (write.record().step().as_str(), write.record().opens()))
            .collect();
        let rows: Vec<(&str, Result<bool, &str>)> = planned
            .receipt()
            .marks()
            .unwrap()
            .rows()
            .iter()
            .map(|row| match row {
                MarkAnswer::Marked {
                    step, acknowledged, ..
                } => (step.as_str(), Ok(*acknowledged)),
                MarkAnswer::Refused { step, refusal } => (step.as_str(), Err(refusal.code())),
            })
            .collect();
        assert_eq!(pointers, [("Big task", opened)]);
        assert_eq!(
            rows,
            [("Big task", Err("opens-a-tree")), ("Small task", Ok(true))]
        );
        assert_eq!(
            planned.receipt().edited().map(NodesEdited::changed),
            Some(&[step("Big task")][..])
        );
    }

    #[test]
    fn a_step_that_owns_a_subtree_keeps_what_it_opens_even_against_a_foreign_tree_and_takes_the_rest_of_its_row()
     {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let foreign = TreeId::new("t_0000000000000009").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let edits = NodeEdits::new(vec![
            NodeEdit::new(step("Last task"))
                .with_label(StepLabel::new("Final").unwrap())
                .with_opens(Opens::Tree(foreign)),
        ])
        .unwrap();

        let planned = plan(account("john-doe", None), &john_doe, root, &edits).unwrap();

        let written: Vec<(&str, &str)> = planned
            .writes()
            .roadmap(root)
            .unwrap()
            .steps()
            .writes()
            .into_iter()
            .map(|write| (write.record().id().as_str(), write.record().label()))
            .collect();
        let edited = planned.receipt().edited().unwrap();
        assert_eq!(written, [("Last task", "Final")]);
        assert_eq!(planned.writes().overlay(root), None);
        assert_eq!(edited.opens_refused(), [step("Last task")]);
        assert_eq!(edited.changed(), [step("Last task")]);
    }

    #[test]
    fn an_edit_names_the_tree_loops_once_it_sets_a_pointer_and_none_when_it_only_clears_one() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let goal = TreeId::new("t_0000000000000002").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let looped_account = || {
            let root_steps = ["Big task", "Small task", "Last task"]
                .map(|id| Step::new(step(id), RecordStamp::Unstamped, FracKey::new("a0")))
                .to_vec();
            let root_pointers = vec![
                Pointer::new(step("Small task"), goal, RecordStamp::Unstamped),
                Pointer::new(step("Last task"), goal, RecordStamp::Unstamped),
            ];
            let root_meta = Some(Meta::new("Original".to_owned()));
            let root_roadmap = Roadmap::new(
                root,
                root_meta,
                root_steps,
                vec![],
                vec![],
                vec![],
                root_pointers,
            )
            .unwrap();

            let goal_steps = vec![Step::new(
                step("Back task"),
                RecordStamp::Unstamped,
                FracKey::new("a0"),
            )];
            let goal_pointers = vec![Pointer::new(
                step("Back task"),
                root,
                RecordStamp::Unstamped,
            )];
            let goal_meta = Some(Meta::new("Goal".to_owned()));
            let goal_roadmap = Roadmap::new(
                goal,
                goal_meta,
                goal_steps,
                vec![],
                vec![],
                vec![],
                goal_pointers,
            )
            .unwrap();

            Account::new(
                AccountId::new("john-doe"),
                vec![Tree::new(root, None), Tree::new(goal, None)],
                vec![root_roadmap, goal_roadmap],
            )
            .unwrap()
        };
        let opened = NodeEdits::new(vec![
            NodeEdit::new(step("Big task")).with_opens(Opens::Tree(goal)),
        ])
        .unwrap();
        let cleared = NodeEdits::new(vec![
            NodeEdit::new(step("Small task")).with_opens(Opens::Nothing),
        ])
        .unwrap();

        let planned = plan(looped_account(), &john_doe, root, &opened).unwrap();
        let cleared = plan(looped_account(), &john_doe, root, &cleared).unwrap();

        let loops = [&planned, &cleared].map(|planned| {
            let diagnostics = planned.receipt().edited().unwrap().diagnostics();
            diagnostics.tree_loops().entries().to_vec()
        });
        let closed = ["Big task", "Last task", "Small task"]
            .map(|id| TreeLoop::new(step(id), vec![goal, root]))
            .to_vec();
        assert_eq!(loops, [closed, vec![]]);
    }
}
