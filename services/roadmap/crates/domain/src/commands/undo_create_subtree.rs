use crate::changes::{Change, Changes};
use crate::commands::inverses::{Proof, Undone};
use crate::errors::CommandRefusal;
use crate::ids::{StepId, TreeId, TreeSeq};
use crate::records::{Parent, Tree};

// `roadmap.undoCreateSubtree {input: {tree, step, subtree}}` (R-8): while nothing reads the subtree but its own act, it
// dies and the step's `branch` clears, together. The step keeps its life.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlantedSubtree {
    tree: TreeId,
    step: StepId,
    subtree: TreeId,
}

impl PlantedSubtree {
    pub fn new(tree: TreeId, step: StepId, subtree: TreeId) -> PlantedSubtree {
        PlantedSubtree {
            tree,
            step,
            subtree,
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn subtree(&self) -> TreeId {
        self.subtree
    }

    pub fn place(&self) -> Parent {
        Parent::new(self.tree, self.step.clone())
    }

    pub fn proof(&self) -> Proof {
        Proof::new().with_owned_branch(self.place()).with_created_tree(self.subtree)
    }

    // The subtree's record as stored, its owner's overlay's seq, and the owner's steps whose pointers open it or a
    // subtree under it, the uprooted step owning none.
    pub fn undo(
        &self,
        record: Option<&Tree>,
        overlay: TreeSeq,
        openers: &[Parent],
    ) -> Result<Undone, CommandRefusal> {
        let named = self.place();
        let place = record.and_then(Tree::parent);
        if place != Some(&named) {
            return Err(CommandRefusal::SubtreeMisplaced {
                subtree: self.subtree,
                named,
                place: place.cloned(),
            });
        }

        if overlay.value() > 0 || !openers.is_empty() {
            return Ok(Undone::ScopeChanged);
        }

        let undone = Changes::new(vec![
            Change::RoadmapEnded { tree: self.subtree },
            Change::BranchWritten {
                tree: self.tree,
                step: self.step.clone(),
                branch: None,
            },
        ]);
        Ok(Undone::Applied(undone))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(id: u64) -> TreeId {
        TreeId::new(&format!("t_{id:016x}")).unwrap()
    }

    fn planted() -> PlantedSubtree {
        PlantedSubtree::new(tree(1), StepId::new("Big task").unwrap(), tree(2))
    }

    #[test]
    fn the_subtree_dies_and_the_branch_clears_unless_something_reads_it() {
        let record = Tree::new(tree(2), Some(planted().place()));
        let opener = Parent::new(tree(5), StepId::new("Small task").unwrap());

        let applied = planted().undo(Some(&record), TreeSeq::new(0), &[]);
        let written = planted().undo(Some(&record), TreeSeq::new(3), &[]);
        let opened = planted().undo(Some(&record), TreeSeq::new(0), &[opener]);

        let undone = Changes::new(vec![
            Change::RoadmapEnded { tree: tree(2) },
            Change::BranchWritten {
                tree: tree(1),
                step: StepId::new("Big task").unwrap(),
                branch: None,
            },
        ]);
        assert_eq!(applied, Ok(Undone::Applied(undone)));
        assert_eq!(written, Ok(Undone::ScopeChanged));
        assert_eq!(opened, Ok(Undone::ScopeChanged));
    }

    #[test]
    fn a_subtree_placed_elsewhere_or_dead_is_misplaced() {
        let elsewhere = Parent::new(tree(1), StepId::new("Small task").unwrap());
        let moved = Tree::new(tree(2), Some(elsewhere.clone()));
        let dead = Tree::new(tree(2), None).with_present(false);

        let refusals = [
            planted().undo(Some(&moved), TreeSeq::new(0), &[]),
            planted().undo(Some(&dead), TreeSeq::new(0), &[]),
            planted().undo(None, TreeSeq::new(0), &[]),
        ];

        let misplaced = |place: Option<Parent>| {
            Err(CommandRefusal::SubtreeMisplaced {
                subtree: tree(2),
                named: planted().place(),
                place,
            })
        };
        assert_eq!(
            refusals,
            [misplaced(Some(elsewhere)), misplaced(None), misplaced(None)]
        );
    }

    #[test]
    fn the_proof_names_the_branch_the_record_and_its_scope() {
        let proof = planted().proof();

        assert_eq!(proof.owned_branches(), [planted().place()]);
        assert_eq!(proof.created_trees(), [tree(2)]);
        assert_eq!(proof.created_scopes(), [tree(2)]);
    }
}
