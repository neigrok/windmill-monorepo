use crate::branches::Branches;
use crate::changes::{Change, Changes};
use crate::commands::inverses::{Proof, Undone};
use crate::errors::{CommandRefusal, RootWrite};
use crate::ids::{TreeId, TreeSeq};
use crate::records::{Parent, Tree};

// `roadmap.undoCreateRoadmap {input: {tree}}` (K-3): while nothing reads the roadmap but its own act, it dies as any
// root dies. An Undo deletes no step elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedRoadmap {
    tree: TreeId,
}

impl CreatedRoadmap {
    pub fn new(tree: TreeId) -> CreatedRoadmap {
        CreatedRoadmap { tree }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn proof(&self) -> Proof {
        Proof::new().with_created_tree(self.tree)
    }

    // The record as stored, its owner's overlay's seq, and the owner's steps elsewhere whose pointers open it or a
    // subtree under it.
    pub fn undo(
        &self,
        branches: &Branches,
        record: Option<&Tree>,
        overlay: TreeSeq,
        openers: &[Parent],
    ) -> Result<Undone, CommandRefusal> {
        let Some(record) = record else {
            return Err(CommandRefusal::UncreatedTree { tree: self.tree });
        };
        branches.refuse_subtree(record, RootWrite::Deletion)?;

        if overlay.value() > 0 || !openers.is_empty() {
            return Ok(Undone::ScopeChanged);
        }

        let ended = Changes::new(vec![Change::RoadmapEnded { tree: self.tree }]);
        Ok(Undone::Applied(ended))
    }
}

#[cfg(test)]
mod tests {
    use crate::errors::Refusal;
    use crate::ids::StepId;

    use super::*;

    fn tree(id: u64) -> TreeId {
        TreeId::new(&format!("t_{id:016x}")).unwrap()
    }

    #[test]
    fn a_root_nothing_reads_dies_and_anything_reading_it_skips() {
        let created = CreatedRoadmap::new(tree(1));
        let record = Tree::new(tree(1), None);
        let branches = Branches::new(vec![&record]);
        let opener = Parent::new(tree(5), StepId::new("Big task").unwrap());

        let applied = created.undo(&branches, Some(&record), TreeSeq::new(0), &[]);
        let written = created.undo(&branches, Some(&record), TreeSeq::new(1), &[]);
        let opened = created.undo(&branches, Some(&record), TreeSeq::new(0), &[opener]);

        let ended = Changes::new(vec![Change::RoadmapEnded { tree: tree(1) }]);
        assert_eq!(applied, Ok(Undone::Applied(ended)));
        assert_eq!(written, Ok(Undone::ScopeChanged));
        assert_eq!(opened, Ok(Undone::ScopeChanged));
    }

    #[test]
    fn a_subtree_is_not_a_root_before_any_skip_and_no_record_is_uncreated() {
        let created = CreatedRoadmap::new(tree(2));
        let root = Tree::new(tree(1), None);
        let place = Parent::new(tree(1), StepId::new("Big task").unwrap());
        let record = Tree::new(tree(2), Some(place.clone()));
        let branches = Branches::new(vec![&root, &record]);

        let placed = created.undo(&branches, Some(&record), TreeSeq::new(1), &[]);
        let uncreated = created.undo(&branches, None, TreeSeq::new(0), &[]);

        assert_eq!(
            placed,
            Err(CommandRefusal::Rule(Refusal::NotARoot {
                tree: tree(2),
                place,
                root: tree(1),
                write: RootWrite::Deletion,
            }))
        );
        assert_eq!(
            uncreated,
            Err(CommandRefusal::UncreatedTree { tree: tree(2) })
        );
    }

    #[test]
    fn the_proof_names_the_created_record_and_its_scope() {
        let proof = CreatedRoadmap::new(tree(1)).proof();

        assert_eq!(proof, Proof::new().with_created_tree(tree(1)));
        assert_eq!(proof.created_scopes(), [tree(1)]);
        assert_eq!(proof.owned_branches(), []);
    }
}
