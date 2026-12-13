use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use crate::account::Account;
use crate::errors::{PlanError, RowList};
use crate::ids::{StepId, TreeId};
use crate::intent::{
    EdgeRegister, MarkRegister, OverlayWrites, RoadmapWrites, StepRegister, Write, Writes,
};
use crate::plans::planned::{Caller, Grant, GraphProblems, Introduced, Planned};
use crate::records::{Life, MarkStatus};
use crate::rules::step_writes::StepWrites;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deletion {
    steps: Vec<StepId>,
    branches: BTreeSet<TreeId>,
    prune: bool,
}

impl Deletion {
    pub const MAX_STEPS: usize = 200;
    pub const MAX_BRANCHES: usize = 200;

    pub fn new(
        steps: Vec<StepId>,
        branches: BTreeSet<TreeId>,
        prune: bool,
    ) -> Result<Deletion, PlanError> {
        if steps.is_empty() || steps.len() > Deletion::MAX_STEPS {
            return Err(PlanError::RowCount {
                list: RowList::Deletions,
                rows: steps.len(),
                max_rows: Deletion::MAX_STEPS,
            });
        }
        if branches.len() > Deletion::MAX_BRANCHES {
            return Err(PlanError::RowCount {
                list: RowList::Branches,
                rows: branches.len(),
                max_rows: Deletion::MAX_BRANCHES,
            });
        }

        let mut rows_by_step: BTreeMap<&StepId, usize> = BTreeMap::new();
        for (row, step) in steps.iter().enumerate() {
            match rows_by_step.entry(step) {
                Entry::Occupied(first) => {
                    return Err(PlanError::RepeatedStep {
                        list: RowList::Deletions,
                        row,
                        step: step.clone(),
                        first_row: *first.get(),
                    });
                }
                Entry::Vacant(vacant) => {
                    vacant.insert(row);
                }
            }
        }

        Ok(Deletion {
            steps,
            branches,
            prune,
        })
    }

    pub fn steps(&self) -> &[StepId] {
        &self.steps
    }

    pub fn branches(&self) -> &BTreeSet<TreeId> {
        &self.branches
    }

    pub fn prune(&self) -> bool {
        self.prune
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodesDeleted {
    steps: Vec<StepId>,
    pruned_edges: usize,
    pruned_marks: usize,
    diagnostics: Introduced,
}

impl NodesDeleted {
    pub fn new(
        steps: Vec<StepId>,
        pruned_edges: usize,
        pruned_marks: usize,
        diagnostics: Introduced,
    ) -> NodesDeleted {
        NodesDeleted {
            steps,
            pruned_edges,
            pruned_marks,
            diagnostics,
        }
    }

    pub fn steps(&self) -> &[StepId] {
        &self.steps
    }

    pub fn pruned_edges(&self) -> usize {
        self.pruned_edges
    }

    pub fn pruned_marks(&self) -> usize {
        self.pruned_marks
    }

    pub fn diagnostics(&self) -> &Introduced {
        &self.diagnostics
    }
}

pub fn plan(
    account: Account,
    caller: &Caller,
    tree: TreeId,
    deletion: &Deletion,
) -> Result<Planned<NodesDeleted>, PlanError> {
    caller.require(Grant::Delete)?;
    let roadmap = caller.writable_roadmap(&account, tree)?;

    let absent: Vec<StepId> =
        deletion.steps().iter().filter(|&step| !roadmap.has_step(step)).cloned().collect();
    if !absent.is_empty() {
        return Err(PlanError::UnknownSteps {
            tree,
            steps: absent,
        });
    }
    StepWrites::new(&account, tree)
        .refuse_unconfirmed_branches(deletion.steps(), deletion.branches())
        .map_err(PlanError::Refused)?;

    let mut overlay = OverlayWrites::default();
    let completed = deletion
        .steps()
        .iter()
        .filter_map(|step| roadmap.mark(step))
        .filter(|mark| mark.is_complete());
    for mark in completed {
        let cleared = mark.clone().with_status(MarkStatus::Unmarked).with_out_of_order(false);
        overlay.add_mark(Write::new(cleared, &[MarkRegister::Mark]));
    }
    let pruned_marks = overlay.marks().writes().len();

    let mut roadmap_writes = RoadmapWrites::default();
    for step in deletion.steps().iter().filter_map(|step| roadmap.step(step)) {
        let died = step.clone().with_present(false);
        roadmap_writes.add_step(Write::new(died, &[StepRegister::Life]));
    }

    if deletion.prune() {
        let targets: BTreeSet<&StepId> = deletion.steps().iter().collect();
        let edges_of_targets = roadmap
            .edges()
            .iter()
            .filter(|edge| edge.present())
            .filter(|edge| targets.contains(edge.from()) || targets.contains(edge.to()));
        for edge in edges_of_targets {
            let pruned = edge.clone().with_present(false);
            roadmap_writes.add_edge(Write::new(pruned, &[EdgeRegister::Life]));
        }
    }
    let pruned_edges = roadmap_writes.edges().writes().len();

    let before = GraphProblems::new(roadmap);
    let writes = Writes::new(tree, roadmap_writes, overlay);
    let after = account.with_writes(&writes);
    let diagnostics = Introduced::new(&before, &after, tree);

    let deleted = NodesDeleted::new(
        deletion.steps().to_vec(),
        pruned_edges,
        pruned_marks,
        diagnostics,
    );
    Ok(Planned::new(writes, deleted))
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, FracKey};
    use crate::intent::RecordWrites;
    use crate::records::{Branch, Edge, Mark, Meta, Parent, Step, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;

    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn account() -> Account {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let steps = vec![
            Step::new(step("Big task"), RecordStamp::Unstamped, FracKey::new("a0")),
            Step::new(
                step("Small task"),
                RecordStamp::Unstamped,
                FracKey::new("a1"),
            ),
            Step::new(
                step("Last task"),
                RecordStamp::Unstamped,
                FracKey::new("a2"),
            )
            .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped))),
        ];
        let edges = vec![
            Edge::new(step("Big task"), step("Small task")),
            Edge::new(step("Small task"), step("Last task")),
            Edge::new(step("Big task"), step("Last task")).with_present(false),
        ];
        let marks = vec![
            Mark::new(
                step("Big task"),
                MarkStatus::Complete,
                RecordStamp::Unstamped,
            ),
            Mark::new(
                step("Small task"),
                MarkStatus::Unmarked,
                RecordStamp::Unstamped,
            ),
        ];
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmap = Roadmap::new(root, meta, steps, edges, vec![], marks, vec![]).unwrap();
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
        let trees = vec![
            Tree::new(root, None),
            Tree::new(subtree, Some(Parent::new(root, step("Last task")))),
        ];

        Account::new(
            AccountId::new("john-doe"),
            trees,
            vec![roadmap, subtree_roadmap],
        )
        .unwrap()
    }

    #[test]
    fn a_delete_writes_the_steps_dead_clears_their_completions_and_prunes_only_when_asked() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Delete]);
        let deletion = Deletion::new(
            vec![step("Big task"), step("Small task")],
            BTreeSet::new(),
            false,
        )
        .unwrap();
        let pruned = Deletion::new(vec![step("Small task")], BTreeSet::new(), true).unwrap();

        let planned = plan(account(), &john_doe, tree, &deletion).unwrap();
        let pruned = plan(account(), &john_doe, tree, &pruned).unwrap();

        let steps: Vec<(&str, bool)> = planned
            .writes()
            .roadmap(tree)
            .unwrap()
            .steps()
            .writes()
            .into_iter()
            .map(|write| (write.record().id().as_str(), write.record().present()))
            .collect();
        let marks: Vec<(&str, MarkStatus)> = planned
            .writes()
            .overlay(tree)
            .unwrap()
            .marks()
            .writes()
            .into_iter()
            .map(|write| (write.record().step().as_str(), write.record().status()))
            .collect();
        let kept_edges = planned.writes().roadmap(tree).unwrap().edges();
        assert_eq!(steps, [("Big task", false), ("Small task", false)]);
        assert_eq!(marks, [("Big task", MarkStatus::Unmarked)]);
        assert_eq!(kept_edges, &RecordWrites::default());
        assert_eq!(
            (
                planned.receipt().pruned_edges(),
                planned.receipt().pruned_marks()
            ),
            (0, 1)
        );

        let pruned_edges: Vec<(&str, &str, bool)> = pruned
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
            .collect();
        assert_eq!(
            pruned_edges,
            [
                ("Big task", "Small task", false),
                ("Small task", "Last task", false)
            ]
        );
        assert_eq!(
            (
                pruned.receipt().pruned_edges(),
                pruned.receipt().pruned_marks()
            ),
            (2, 0)
        );
    }

    #[test]
    fn a_delete_is_refused_without_the_delete_grant_for_an_absent_step_and_an_unnamed_branch() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let writer = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let deleter = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Delete]);
        let plain = Deletion::new(vec![step("Big task")], BTreeSet::new(), false).unwrap();
        let absent = Deletion::new(
            vec![step("Nowhere"), step("Big task")],
            BTreeSet::new(),
            false,
        )
        .unwrap();
        let branch_owner = Deletion::new(vec![step("Last task")], BTreeSet::new(), false).unwrap();

        let ungranted = plan(account(), &writer, tree, &plain);
        let unknown = plan(account(), &deleter, tree, &absent);
        let unconfirmed = plan(account(), &deleter, tree, &branch_owner);

        assert_eq!(
            ungranted.map(|planned| planned.receipt().pruned_edges()),
            Err(PlanError::NotGranted {
                grant: Grant::Delete
            })
        );
        assert_eq!(
            unknown.map(|planned| planned.receipt().pruned_edges()),
            Err(PlanError::UnknownSteps {
                tree,
                steps: vec![step("Nowhere")],
            })
        );
        assert_eq!(
            unconfirmed
                .map_err(|error| error.to_string())
                .map(|planned| planned.writes().is_empty()),
            Err(r#"a delete of steps of t_0000000000000001 does not name the subtrees these steps own: "Last task" owns t_0000000000000002"#.to_owned())
        );
    }
}
