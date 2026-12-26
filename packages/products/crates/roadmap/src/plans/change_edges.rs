use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::account::Account;
use crate::errors::{Capacity, EdgeList, PlanError, RowList};
use crate::ids::TreeId;
use crate::intent::{EdgeRegister, OverlayWrites, RoadmapWrites, Write, Writes};
use crate::plans::planned::{Caller, Grant, GraphProblems, Introduced, Planned};
use crate::records::EdgeKey;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgeChanges {
    add: Vec<EdgeKey>,
    remove: Vec<EdgeKey>,
}

impl EdgeChanges {
    pub const MAX_EDGES: usize = 500;

    pub fn new(add: Vec<EdgeKey>, remove: Vec<EdgeKey>) -> Result<EdgeChanges, PlanError> {
        let edge_count = add.len() + remove.len();
        if edge_count == 0 || edge_count > EdgeChanges::MAX_EDGES {
            return Err(PlanError::RowCount {
                list: RowList::EdgeChanges,
                rows: edge_count,
                max_rows: EdgeChanges::MAX_EDGES,
            });
        }

        let mut lists_by_edge: BTreeMap<&EdgeKey, EdgeList> = BTreeMap::new();
        let removed = remove.iter().map(|edge| (edge, EdgeList::Remove));
        let added = add.iter().map(|edge| (edge, EdgeList::Add));
        for (edge, list) in removed.chain(added) {
            match lists_by_edge.entry(edge) {
                Entry::Occupied(first) => {
                    return Err(PlanError::RepeatedEdge {
                        from: edge.from().clone(),
                        to: edge.to().clone(),
                        first: *first.get(),
                        again: list,
                    });
                }
                Entry::Vacant(vacant) => {
                    vacant.insert(list);
                }
            }
        }

        Ok(EdgeChanges { add, remove })
    }

    pub fn add(&self) -> &[EdgeKey] {
        &self.add
    }

    pub fn remove(&self) -> &[EdgeKey] {
        &self.remove
    }

    pub fn edge_count(&self) -> usize {
        self.add.len() + self.remove.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgesChanged {
    added: Vec<EdgeKey>,
    removed: Vec<EdgeKey>,
    unchanged_edges: usize,
    diagnostics: Introduced,
}

impl EdgesChanged {
    pub fn new(
        added: Vec<EdgeKey>,
        removed: Vec<EdgeKey>,
        unchanged_edges: usize,
        diagnostics: Introduced,
    ) -> EdgesChanged {
        EdgesChanged {
            added,
            removed,
            unchanged_edges,
            diagnostics,
        }
    }

    pub fn added(&self) -> &[EdgeKey] {
        &self.added
    }

    pub fn removed(&self) -> &[EdgeKey] {
        &self.removed
    }

    pub fn unchanged_edges(&self) -> usize {
        self.unchanged_edges
    }

    pub fn diagnostics(&self) -> &Introduced {
        &self.diagnostics
    }

    pub fn lands_nothing(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

pub fn plan(
    account: Account,
    caller: &Caller,
    tree: TreeId,
    changes: &EdgeChanges,
) -> Result<Planned<EdgesChanged>, PlanError> {
    caller.require(Grant::Write)?;
    let roadmap = caller.writable_roadmap(&account, tree)?;

    let removed: Vec<EdgeKey> = changes
        .remove()
        .iter()
        .filter(|&edge| roadmap.has_edge(edge.from(), edge.to()))
        .cloned()
        .collect();

    let absent_endpoint = changes
        .add()
        .iter()
        .flat_map(|edge| [edge.from(), edge.to()])
        .find(|&endpoint| !roadmap.has_step(endpoint));
    if let Some(endpoint) = absent_endpoint {
        return Err(PlanError::UnknownSteps {
            tree,
            steps: vec![endpoint.clone()],
        });
    }
    let added: Vec<EdgeKey> = changes
        .add()
        .iter()
        .filter(|&edge| !roadmap.has_edge(edge.from(), edge.to()))
        .cloned()
        .collect();

    let edges_after = roadmap.present_edges() - removed.len() + added.len();
    roadmap.refuse_growth(Capacity::Edges, edges_after)?;

    let mut roadmap_writes = RoadmapWrites::default();
    for edge in &removed {
        let died = edge.edge().with_present(false);
        roadmap_writes.add_edge(Write::new(died, &[EdgeRegister::Life]));
    }
    for edge in &added {
        roadmap_writes.add_edge(Write::new(edge.edge(), &[EdgeRegister::Life]));
    }

    let before = GraphProblems::new(roadmap);
    let writes = Writes::new(tree, roadmap_writes, OverlayWrites::default());
    let after = account.with_writes(&writes);
    let diagnostics = Introduced::new(&before, &after, tree);

    let unchanged_edges = changes.edge_count() - added.len() - removed.len();
    let changed = EdgesChanged::new(added, removed, unchanged_edges, diagnostics);
    Ok(Planned::new(writes, changed))
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, FracKey, StepId};
    use crate::records::{Edge, Life, Meta, Step, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;

    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn edge(from: &str, to: &str) -> EdgeKey {
        EdgeKey::new(step(from), step(to))
    }

    fn john_doe() -> Caller {
        Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write])
    }

    fn account(tree: TreeId, steps: Vec<Step>, edges: Vec<Edge>) -> Account {
        let meta = Meta::new("Original".to_owned());
        let roadmap = Roadmap::new(tree, Some(meta), steps, edges, vec![], vec![], vec![]).unwrap();

        Account::new(
            AccountId::new("john-doe"),
            vec![Tree::new(tree, None)],
            vec![roadmap],
        )
        .unwrap()
    }

    fn tasks() -> Vec<Step> {
        ["Big task", "Small task", "Last task"]
            .map(|id| Step::new(step(id), RecordStamp::Unstamped).with_ord(FracKey::new(id)))
            .to_vec()
    }

    #[test]
    fn a_change_lands_the_edges_that_differ_and_names_the_loop_it_closes() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let held = vec![
            edge("Big task", "Small task").edge(),
            edge("Small task", "Last task").edge(),
            edge("Last task", "Small task").edge().with_present(false),
        ];
        let changes = EdgeChanges::new(
            vec![
                edge("Last task", "Big task"),
                edge("Big task", "Small task"),
            ],
            vec![edge("Small task", "Big task")],
        )
        .unwrap();

        let planned = plan(account(tree, tasks(), held), &john_doe(), tree, &changes).unwrap();

        let receipt = planned.receipt();
        let written: Vec<(&str, &str, bool)> = planned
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
        assert_eq!(receipt.added(), [edge("Last task", "Big task")]);
        assert_eq!(receipt.removed(), []);
        assert_eq!(receipt.unchanged_edges(), 2);
        assert_eq!(written, [("Last task", "Big task", true)]);
        let diagnostics = receipt.diagnostics();
        let cycle = vec![step("Big task"), step("Last task"), step("Small task")];
        assert_eq!(
            (diagnostics.problems().cycles(), diagnostics.clean()),
            (&[cycle][..], false)
        );
    }

    #[test]
    fn a_change_is_refused_for_a_repeated_edge_an_empty_batch_and_an_absent_endpoint() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let added_twice = EdgeChanges::new(
            vec![
                edge("Big task", "Small task"),
                edge("Big task", "Small task"),
            ],
            vec![],
        );
        let added_and_removed = EdgeChanges::new(
            vec![edge("Big task", "Small task")],
            vec![edge("Big task", "Small task")],
        );
        let empty = EdgeChanges::new(vec![], vec![]);
        let to_nowhere = EdgeChanges::new(vec![edge("Big task", "Gone task")], vec![]).unwrap();

        let refused = plan(
            account(tree, tasks(), vec![]),
            &john_doe(),
            tree,
            &to_nowhere,
        );

        assert_eq!(
            added_twice,
            Err(PlanError::RepeatedEdge {
                from: step("Big task"),
                to: step("Small task"),
                first: EdgeList::Add,
                again: EdgeList::Add,
            })
        );
        assert_eq!(
            added_and_removed.map_err(|error| error.to_string()),
            Err("the add list names the edge \"Big task\" -> \"Small task\" that the remove list names".to_owned())
        );
        assert_eq!(
            empty,
            Err(PlanError::RowCount {
                list: RowList::EdgeChanges,
                rows: 0,
                max_rows: 500
            })
        );
        assert_eq!(
            refused,
            Err(PlanError::UnknownSteps {
                tree,
                steps: vec![step("Gone task")],
            })
        );
    }

    #[test]
    fn a_full_tree_takes_an_edge_for_one_it_gives_up_and_refuses_one_more() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let ids: Vec<StepId> = (0..201).map(|index| step(&format!("Task {index:03}"))).collect();
        let steps: Vec<Step> = ids
            .iter()
            .map(|id| Step::new(id.clone(), RecordStamp::Unstamped).with_ord(FracKey::new("a0")))
            .collect();
        let pairs: Vec<EdgeKey> = ids
            .iter()
            .enumerate()
            .flat_map(|(index, from)| {
                ids[index + 1..].iter().map(|to| EdgeKey::new(from.clone(), to.clone()))
            })
            .collect();
        let held: Vec<Edge> = pairs[..Roadmap::MAX_EDGES].iter().map(EdgeKey::edge).collect();
        let first_held = pairs[0].clone();
        let first_free = pairs[Roadmap::MAX_EDGES].clone();
        let swapped = EdgeChanges::new(vec![first_free.clone()], vec![first_held.clone()]).unwrap();
        let grown = EdgeChanges::new(vec![first_free], vec![]).unwrap();

        let planned = plan(
            account(tree, steps.clone(), held.clone()),
            &john_doe(),
            tree,
            &swapped,
        );
        let refused = plan(account(tree, steps, held), &john_doe(), tree, &grown);

        assert_eq!(
            planned.map(|planned| planned.receipt().removed().to_vec()),
            Ok(vec![first_held])
        );
        assert_eq!(
            refused,
            Err(PlanError::OverCapacity {
                tree,
                capacity: Capacity::Edges,
                after: 20001,
                max: 20000,
            })
        );
    }
}
