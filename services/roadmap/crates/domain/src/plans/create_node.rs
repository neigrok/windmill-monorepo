use std::collections::BTreeSet;

use crate::account::Account;
use crate::errors::{Capacity, LinksMode, PlanError, Unnamed};
use crate::ids::{FracKey, KindId, StepId, TreeId};
use crate::intent::{EdgeRegister, OverlayWrites, RoadmapWrites, StepRegister, Write, Writes};
use crate::plans::planned::{Caller, Grant, GraphProblems, HueChoice, Introduced, Planned};
use crate::plans::pointers::{Opens, SentPointer, SentPointers};
use crate::records::{Edge, Hue, Step};
use crate::roadmap::Roadmap;
use crate::time::RecordStamp;
use crate::values::{Links, StepDescription, StepIcon, StepLabel};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewNode {
    id: Option<StepId>,
    label: StepLabel,
    icon: Option<StepIcon>,
    hue: HueChoice,
    description: Option<StepDescription>,
    links: Option<Links>,
    prerequisites: Vec<StepId>,
    opens: Option<Opens>,
}

impl NewNode {
    pub fn new(label: StepLabel) -> NewNode {
        NewNode {
            id: None,
            label,
            icon: None,
            hue: HueChoice::default(),
            description: None,
            links: None,
            prerequisites: Vec::new(),
            opens: None,
        }
    }

    pub fn with_id(self, id: StepId) -> NewNode {
        NewNode {
            id: Some(id),
            ..self
        }
    }

    pub fn with_icon(self, icon: StepIcon) -> NewNode {
        NewNode {
            icon: Some(icon),
            ..self
        }
    }

    pub fn with_hue(self, hue: HueChoice) -> NewNode {
        NewNode { hue, ..self }
    }

    pub fn with_description(self, description: StepDescription) -> NewNode {
        NewNode {
            description: Some(description),
            ..self
        }
    }

    pub fn with_links(self, links: Links) -> NewNode {
        NewNode {
            links: Some(links),
            ..self
        }
    }

    pub fn with_prerequisites(self, prerequisites: Vec<StepId>) -> NewNode {
        NewNode {
            prerequisites,
            ..self
        }
    }

    pub fn with_opens(self, opens: Opens) -> NewNode {
        NewNode {
            opens: Some(opens),
            ..self
        }
    }

    pub fn id(&self) -> Option<&StepId> {
        self.id.as_ref()
    }

    pub fn label(&self) -> &StepLabel {
        &self.label
    }

    pub fn hue(&self) -> &HueChoice {
        &self.hue
    }

    pub fn prerequisites(&self) -> &[StepId] {
        &self.prerequisites
    }

    pub fn opens(&self) -> Option<Opens> {
        self.opens
    }

    pub fn shown_links(&self) -> Result<Option<Links>, PlanError> {
        let Some(links) = &self.links else {
            return Ok(None);
        };

        let shown = links.clone().shown(&[]).map_err(|error| PlanError::Links {
            row: None,
            mode: LinksMode::Replace,
            error,
        })?;
        Ok(Some(shown))
    }

    pub fn step_write(
        &self,
        roadmap: &Roadmap,
        step: StepId,
        color: Hue,
        links: Option<Links>,
    ) -> Write<Step> {
        let mut registers = vec![
            StepRegister::Life,
            StepRegister::Label,
            StepRegister::Icon,
            StepRegister::Color,
        ];
        let unwritten = match roadmap.step(&step) {
            Some(held) => held.clone(),
            None => {
                registers.push(StepRegister::Ord);
                Step::new(
                    step,
                    RecordStamp::Unstamped,
                    FracKey::after(roadmap.last_step_ord()),
                )
            }
        };

        let mut created = unwritten
            .with_present(true)
            .with_label(self.label.as_str().to_owned())
            .with_icon(self.icon.as_ref().map_or("", StepIcon::as_str).to_owned())
            .with_color(color);

        let description = self.description.as_ref();
        if let Some(description) = description.filter(|text| !text.as_str().is_empty()) {
            created = created.with_description(description.as_str().to_owned());
            registers.push(StepRegister::Description);
        }
        if let Some(links) = links.filter(|links| !links.links().is_empty()) {
            created = created.with_links(links.links().to_vec());
            registers.push(StepRegister::Links);
        }

        Write::new(created, &registers)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeCreated {
    step: StepId,
    kind: Option<KindId>,
    opens_refused: Vec<StepId>,
    diagnostics: Introduced,
}

impl NodeCreated {
    pub fn new(
        step: StepId,
        kind: Option<KindId>,
        opens_refused: Vec<StepId>,
        diagnostics: Introduced,
    ) -> NodeCreated {
        NodeCreated {
            step,
            kind,
            opens_refused,
            diagnostics,
        }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn kind(&self) -> Option<&KindId> {
        self.kind.as_ref()
    }

    pub fn opens_refused(&self) -> &[StepId] {
        &self.opens_refused
    }

    pub fn diagnostics(&self) -> &Introduced {
        &self.diagnostics
    }
}

pub fn plan(
    account: Account,
    caller: &Caller,
    tree: TreeId,
    node: &NewNode,
) -> Result<Planned<NodeCreated>, PlanError> {
    caller.require(Grant::Write)?;
    let roadmap = caller.writable_roadmap(&account, tree)?;
    let step = match node.id() {
        Some(id) => id.clone(),
        None => roadmap.derived_step_id(node.label().as_str()),
    };

    let links = node.shown_links()?;

    let legend = roadmap.present_kinds();
    let color = node.hue().resolved(&legend, None, None)?;
    if node.hue().is_empty() {
        let unnamed = vec![Unnamed::new(None, node.id().cloned())];
        HueChoice::refuse_unnamed(&legend, unnamed, false)?;
    }
    let color = color.unwrap_or(Hue::UNNAMED);

    if !roadmap.has_step(&step) {
        roadmap.refuse_growth(Capacity::Steps, roadmap.present_steps() + 1)?;
    }

    let new_prerequisites: BTreeSet<&StepId> = node
        .prerequisites()
        .iter()
        .filter(|&prerequisite| !roadmap.has_edge(prerequisite, &step))
        .collect();
    roadmap.refuse_growth(
        Capacity::Edges,
        roadmap.present_edges() + new_prerequisites.len(),
    )?;

    let mut sent_pointers = SentPointers::default();
    if let Some(opens) = node.opens() {
        sent_pointers.add(SentPointer::new(None, step.clone(), opens));
    }
    sent_pointers.refuse_foreign(&account, tree)?;
    let opens_refused = sent_pointers.refused(&account, tree);

    let mut roadmap_writes = RoadmapWrites::default();
    roadmap_writes.add_step(node.step_write(roadmap, step.clone(), color, links));
    for &prerequisite in &new_prerequisites {
        let edge = Edge::new(prerequisite.clone(), step.clone());
        roadmap_writes.add_edge(Write::new(edge, &[EdgeRegister::Life]));
    }

    let mut written_pointers = SentPointers::default();
    let opens = node.opens().unwrap_or(Opens::Nothing);
    written_pointers.add(SentPointer::new(None, step.clone(), opens));
    let mut overlay = OverlayWrites::default();
    for pointer in written_pointers.pointer_writes(&account, tree) {
        overlay.add_pointer(pointer);
    }

    let kind = match node.hue().kind() {
        Some(kind) => Some(kind.clone()),
        None => legend.iter().find(|kind| kind.hue() == color).map(|kind| kind.id().clone()),
    };

    let before = GraphProblems::new(roadmap);
    let writes = Writes::new(tree, roadmap_writes, overlay);
    let after = account.with_writes(&writes);
    let diagnostics = Introduced::new(&before, &after, tree);

    let created = NodeCreated::new(step, kind, opens_refused, diagnostics);
    Ok(Planned::new(writes, created))
}

#[cfg(test)]
mod tests {
    use crate::ids::AccountId;
    use crate::records::{Kind, Life, Meta, Pointer, Tree};

    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn account(kind_hue: Hue) -> Account {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let steps = vec![
            Step::new(step("big-task"), RecordStamp::Unstamped, FracKey::new("a0")),
            Step::new(
                step("small-task"),
                RecordStamp::Unstamped,
                FracKey::new("az"),
            ),
            Step::new(
                step("gone-task"),
                RecordStamp::Unstamped,
                FracKey::new("a5"),
            )
            .with_label("Gone".to_owned())
            .with_present(false),
        ];
        let kinds = vec![
            Kind::new(
                KindId::new("build").unwrap(),
                RecordStamp::Unstamped,
                FracKey::new("a0"),
            )
            .with_hue(kind_hue),
        ];
        let opened = TreeId::new("t_0000000000000002").unwrap();
        let pointers = vec![Pointer::new(
            step("gone-task"),
            opened,
            RecordStamp::Unstamped,
        )];
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmap = Roadmap::new(tree, meta, steps, vec![], kinds, vec![], pointers).unwrap();

        let meta = Some(Meta::new("Opened".to_owned()));
        let opened_roadmap =
            Roadmap::new(opened, meta, vec![], vec![], vec![], vec![], vec![]).unwrap();

        Account::new(
            AccountId::new("john-doe"),
            vec![Tree::new(tree, None), Tree::new(opened, None)],
            vec![roadmap, opened_roadmap],
        )
        .unwrap()
    }

    #[test]
    fn a_new_node_takes_a_free_derived_id_the_key_after_the_last_and_its_prerequisite_edges() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let node = NewNode::new(StepLabel::new("Big task!").unwrap())
            .with_hue(HueChoice::new(Some(Hue::Olive), None))
            .with_prerequisites(vec![step("big-task"), step("small-task"), step("big-task")]);

        let planned = plan(account(Hue::Olive), &john_doe, tree, &node).unwrap();

        let roadmap_writes = planned.writes().roadmap(tree).unwrap();
        let steps: Vec<(&str, Vec<StepRegister>, &str, &str, Hue)> = roadmap_writes
            .steps()
            .writes()
            .into_iter()
            .map(|write| {
                let step = write.record();
                let registers = write.registers().iter().copied().collect();
                (
                    step.id().as_str(),
                    registers,
                    step.ord().as_str(),
                    step.label(),
                    step.color(),
                )
            })
            .collect();
        let edges: Vec<(&str, &str)> = roadmap_writes
            .edges()
            .writes()
            .into_iter()
            .map(|write| (write.record().from().as_str(), write.record().to().as_str()))
            .collect();
        assert_eq!(
            steps,
            [(
                "big-task-2",
                vec![
                    StepRegister::Life,
                    StepRegister::Label,
                    StepRegister::Icon,
                    StepRegister::Color,
                    StepRegister::Ord,
                ],
                "b00",
                "Big task!",
                Hue::Olive,
            )]
        );
        assert_eq!(
            edges,
            [("big-task", "big-task-2"), ("small-task", "big-task-2")]
        );
        assert_eq!(planned.receipt().step(), &step("big-task-2"));
        assert_eq!(
            planned.receipt().kind(),
            Some(&KindId::new("build").unwrap())
        );
    }

    #[test]
    fn a_node_created_on_a_deleted_id_comes_back_in_its_place_and_keeps_its_pointer_only_when_resent()
     {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let opened = TreeId::new("t_0000000000000002").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let node = NewNode::new(StepLabel::new("Gone again").unwrap())
            .with_id(step("gone-task"))
            .with_hue(HueChoice::new(None, Some(KindId::new("build").unwrap())));
        let resent = node.clone().with_opens(Opens::Tree(opened));

        let planned = plan(account(Hue::Terracotta), &john_doe, tree, &node).unwrap();
        let kept = plan(account(Hue::Terracotta), &john_doe, tree, &resent).unwrap();

        let steps: Vec<(&str, Vec<StepRegister>, &str, bool)> = planned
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
                    step.ord().as_str(),
                    step.present(),
                )
            })
            .collect();
        assert_eq!(
            steps,
            [(
                "gone-task",
                vec![
                    StepRegister::Life,
                    StepRegister::Label,
                    StepRegister::Icon,
                    StepRegister::Color,
                ],
                "a5",
                true,
            )]
        );

        let pointers: Vec<(&str, bool)> = planned
            .writes()
            .overlay(tree)
            .unwrap()
            .pointers()
            .writes()
            .into_iter()
            .map(|write| (write.record().step().as_str(), write.record().present()))
            .collect();
        assert_eq!(pointers, [("gone-task", false)]);
        assert_eq!(kept.writes().overlay(tree), None);
    }

    #[test]
    fn a_full_tree_refuses_a_new_node() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let steps: Vec<Step> = (0..Roadmap::MAX_STEPS)
            .map(|index| {
                let id = step(&format!("task-{index:05}"));
                Step::new(id, RecordStamp::Unstamped, FracKey::new("a0"))
            })
            .collect();
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmap = Roadmap::new(tree, meta, steps, vec![], vec![], vec![], vec![]).unwrap();
        let account = Account::new(
            AccountId::new("john-doe"),
            vec![Tree::new(tree, None)],
            vec![roadmap],
        )
        .unwrap();
        let node = NewNode::new(StepLabel::new("Big task").unwrap());

        let refused = plan(account, &john_doe, tree, &node);

        assert_eq!(
            refused,
            Err(PlanError::OverCapacity {
                tree,
                capacity: Capacity::Steps,
                after: 10001,
                max: 10000,
            })
        );
    }

    #[test]
    fn a_node_that_names_no_hue_is_refused_while_no_kind_wears_the_unnamed_one() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let node = NewNode::new(StepLabel::new("Small task").unwrap());

        let refused = plan(account(Hue::Olive), &john_doe, tree, &node);
        let planned = plan(account(Hue::Terracotta), &john_doe, tree, &node);

        let olive_legend = vec![
            Kind::new(
                KindId::new("build").unwrap(),
                RecordStamp::Unstamped,
                FracKey::new("a0"),
            )
            .with_hue(Hue::Olive),
        ];
        assert_eq!(
            refused,
            Err(PlanError::UnnamedHue {
                steps: vec![Unnamed::new(None, None)],
                legend: olive_legend,
                legend_of_the_batch: false,
            })
        );
        assert_eq!(
            planned.map(|planned| planned.receipt().kind().cloned()),
            Ok(Some(KindId::new("build").unwrap()))
        );
    }

    #[test]
    fn a_node_is_refused_for_an_unknown_kind_a_color_its_kind_does_not_wear_and_a_tree_not_its_own()
    {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let elsewhere = TreeId::new("t_0000000000000009").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let jane_doe = Caller::new(AccountId::new("jane-doe"), &[Grant::Read, Grant::Write]);
        let label = StepLabel::new("Small task").unwrap();
        let unknown_kind = NewNode::new(label.clone())
            .with_hue(HueChoice::new(None, Some(KindId::new("learn").unwrap())));
        let other_color = NewNode::new(label.clone()).with_hue(HueChoice::new(
            Some(Hue::Gold),
            Some(KindId::new("build").unwrap()),
        ));
        let foreign_opens = NewNode::new(label.clone())
            .with_hue(HueChoice::new(Some(Hue::Olive), None))
            .with_opens(Opens::Tree(elsewhere));
        let plain = NewNode::new(label).with_hue(HueChoice::new(Some(Hue::Olive), None));

        let unknown = plan(account(Hue::Olive), &john_doe, tree, &unknown_kind);
        let mismatched = plan(account(Hue::Olive), &john_doe, tree, &other_color);
        let foreign = plan(account(Hue::Olive), &john_doe, tree, &foreign_opens);
        let absent = plan(account(Hue::Olive), &jane_doe, tree, &plain);

        assert_eq!(
            unknown.map(|planned| planned.receipt().step().clone()),
            Err(PlanError::UnknownKind {
                row: None,
                kind: KindId::new("learn").unwrap(),
                legend: vec![KindId::new("build").unwrap()],
            })
        );
        assert_eq!(
            mismatched.map(|planned| planned.receipt().step().clone()),
            Err(PlanError::HueMismatch {
                row: None,
                kind: KindId::new("build").unwrap(),
                hue: Hue::Olive,
                color: Hue::Gold,
            })
        );
        assert_eq!(
            foreign.map(|planned| planned.receipt().step().clone()),
            Err(PlanError::OpensNotYours {
                row: None,
                opens: elsewhere,
            })
        );
        assert_eq!(
            absent.map(|planned| planned.receipt().step().clone()),
            Err(PlanError::NoSuchTree { tree })
        );
    }
}
