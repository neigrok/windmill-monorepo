use crate::commands::create_subtree::{Planting, ProposedId};
use crate::commands::inverses::{Proof, Undone};
use crate::errors::CommandRefusal;
use crate::roadmap::Roadmap;

// `roadmap.redoCreateSubtree {input: {tree, root, step, subtree}}` (R-8): while the step's `branch` is still the one the
// Undo wrote, a new subtree under a fresh id, as `roadmap.createSubtree` steps 5 and 6 plant one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replanting {
    planting: Planting,
}

impl Replanting {
    pub fn new(planting: Planting) -> Replanting {
        Replanting { planting }
    }

    pub fn planting(&self) -> &Planting {
        &self.planting
    }

    pub fn proof(&self) -> Proof {
        Proof::new().with_owned_branch(self.planting.place())
    }

    pub fn replant(
        &self,
        holder: &Roadmap,
        proposed: ProposedId,
    ) -> Result<Undone, CommandRefusal> {
        let planted = self.planting.plant(holder, proposed)?;

        Ok(Undone::Applied(planted))
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{StepId, TreeId};

    use super::*;

    fn tree(id: u64) -> TreeId {
        TreeId::new(&format!("t_{id:016x}")).unwrap()
    }

    #[test]
    fn the_proof_names_only_the_branch_the_undo_wrote() {
        let planting = Planting::new(tree(1), tree(1), StepId::new("Big task").unwrap(), tree(2));

        let proof = Replanting::new(planting.clone()).proof();

        assert_eq!(proof, Proof::new().with_owned_branch(planting.place()));
    }
}
