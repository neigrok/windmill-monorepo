use std::collections::{BTreeMap, BTreeSet};

use crate::account::{Account, OpeningKind};
use crate::errors::{PlanRefusal, UnconfirmedBranch};
use crate::ids::{AccountId, StepId, TreeId};
use crate::records::{Life, Pointer, Step};

pub struct StepWrites<'a> {
    account: &'a Account,
    tree: TreeId,
}

impl<'a> StepWrites<'a> {
    pub fn new(account: &'a Account, tree: TreeId) -> StepWrites<'a> {
        StepWrites { account, tree }
    }

    pub fn present_step(&self, step: &StepId) -> Result<&'a Step, PlanRefusal> {
        self.account
            .roadmap(self.tree)
            .and_then(|roadmap| roadmap.step(step))
            .filter(|record| record.present())
            .ok_or_else(|| PlanRefusal::StepGone {
                tree: self.tree,
                step: step.clone(),
            })
    }

    pub fn refuse_unconfirmed_branches(
        &self,
        steps: &[StepId],
        named: &BTreeSet<TreeId>,
    ) -> Result<(), PlanRefusal> {
        let unconfirmed: BTreeMap<&StepId, TreeId> = steps
            .iter()
            .filter(|&step| self.present_step(step).is_ok())
            .filter_map(|step| Some((step, self.account.owned_subtree(self.tree, step)?)))
            .filter(|(_, subtree)| !named.contains(subtree))
            .collect();
        if unconfirmed.is_empty() {
            return Ok(());
        }

        Err(PlanRefusal::BranchUnconfirmed {
            tree: self.tree,
            unconfirmed: unconfirmed
                .into_iter()
                .map(|(step, subtree)| UnconfirmedBranch::new(step.clone(), subtree))
                .collect(),
        })
    }

    pub fn refuse_pointer(&self, step: &StepId, opens: Option<TreeId>) -> Result<(), PlanRefusal> {
        let Some(subtree) = self.account.owned_subtree(self.tree, step) else {
            return Ok(());
        };
        if opens == Some(subtree) {
            return Ok(());
        }

        let held = self
            .account
            .roadmap(self.tree)
            .and_then(|roadmap| roadmap.pointer(step))
            .filter(|pointer| pointer.present())
            .map(Pointer::opens);
        if opens == held {
            return Ok(());
        }

        Err(PlanRefusal::OwnsASubtree {
            tree: self.tree,
            step: step.clone(),
            subtree,
            opens,
        })
    }

    pub fn refuse_mark(&self, writer: &AccountId, step: &StepId) -> Result<(), PlanRefusal> {
        let Some(opening) = self.account.followed_opening(self.tree, step) else {
            return Ok(());
        };

        if writer == self.account.owner() {
            return Err(PlanRefusal::OpensATree {
                tree: self.tree,
                step: step.clone(),
                opens: opening.tree(),
            });
        }

        match opening.kind() {
            OpeningKind::Subtree => Err(PlanRefusal::ShowsOwnersProgress {
                tree: self.tree,
                step: step.clone(),
                subtree: opening.tree(),
            }),
            OpeningKind::Pointer => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::FracKey;
    use crate::records::{Branch, Meta, Parent, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;

    use super::*;

    fn account(owning_step_pointer: Option<TreeId>) -> Account {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let opened = TreeId::new("t_0000000000000003").unwrap();
        let step = |id: &str| StepId::new(id).unwrap();
        let trees = vec![
            Tree::new(root, None),
            Tree::new(subtree, Some(Parent::new(root, step("Big task")))),
            Tree::new(opened, None),
        ];

        let steps = vec![
            Step::new(step("Big task"), RecordStamp::Unstamped, FracKey::new("a0"))
                .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped))),
            Step::new(
                step("Small task"),
                RecordStamp::Unstamped,
                FracKey::new("a1"),
            ),
            Step::new(
                step("Gone task"),
                RecordStamp::Unstamped,
                FracKey::new("a2"),
            )
            .with_present(false),
            Step::new(step("Opener"), RecordStamp::Unstamped, FracKey::new("a3")),
        ];
        let opener = Pointer::new(step("Opener"), opened, RecordStamp::Unstamped);
        let pointers = match owning_step_pointer {
            Some(opens) => vec![
                opener,
                Pointer::new(step("Big task"), opens, RecordStamp::Unstamped),
            ],
            None => vec![opener],
        };
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmap = Roadmap::new(root, meta, steps, vec![], vec![], vec![], pointers).unwrap();

        Account::new(AccountId::new("John Doe"), trees, vec![roadmap]).unwrap()
    }

    #[test]
    fn a_write_to_a_step_that_is_gone_is_refused_step_gone() {
        let account = account(None);
        let writes = StepWrites::new(&account, TreeId::new("t_0000000000000001").unwrap());

        let written = ["Small task", "Gone task", "Nowhere"].map(|step| {
            writes
                .present_step(&StepId::new(step).unwrap())
                .map(|step| step.id().as_str())
                .map_err(|refusal| (refusal.code(), refusal.to_string()))
        });

        assert_eq!(
            written,
            [
                Ok("Small task"),
                Err((
                    "step-gone",
                    r#"t_0000000000000001 holds no present step "Gone task""#.to_owned()
                )),
                Err((
                    "step-gone",
                    r#"t_0000000000000001 holds no present step "Nowhere""#.to_owned()
                )),
            ]
        );
    }

    #[test]
    fn a_delete_of_a_step_that_owns_a_subtree_names_the_subtree() {
        let account = account(None);
        let writes = StepWrites::new(&account, TreeId::new("t_0000000000000001").unwrap());
        let deleted =
            ["Small task", "Big task", "Gone task"].map(|step| StepId::new(step).unwrap());
        let subtree = TreeId::new("t_0000000000000002").unwrap();

        let unnamed = writes.refuse_unconfirmed_branches(&deleted, &BTreeSet::new());
        let named = writes.refuse_unconfirmed_branches(&deleted, &BTreeSet::from([subtree]));

        assert_eq!(
            unnamed.map_err(|refusal| (refusal.code(), refusal.to_string())),
            Err((
                "branch-unconfirmed",
                r#"a delete of steps of t_0000000000000001 does not name the subtrees these steps own: "Big task" owns t_0000000000000002"#.to_owned()
            ))
        );
        assert_eq!(named, Ok(()));
    }

    #[test]
    fn a_step_that_owns_a_subtree_takes_no_other_pointer() {
        let opened = TreeId::new("t_0000000000000003").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let owning = StepId::new("Big task").unwrap();
        let plain = StepId::new("Small task").unwrap();
        let unheld = account(None);
        let held = account(Some(opened));
        let root = TreeId::new("t_0000000000000001").unwrap();

        let admitted = [
            StepWrites::new(&unheld, root).refuse_pointer(&owning, Some(subtree)),
            StepWrites::new(&unheld, root).refuse_pointer(&owning, None),
            StepWrites::new(&held, root).refuse_pointer(&owning, Some(opened)),
            StepWrites::new(&unheld, root).refuse_pointer(&plain, Some(opened)),
        ];
        let refused = [
            StepWrites::new(&unheld, root).refuse_pointer(&owning, Some(opened)),
            StepWrites::new(&held, root).refuse_pointer(&owning, None),
        ]
        .map(|written| written.map_err(|refusal| (refusal.code(), refusal.to_string())));

        assert_eq!(admitted, [Ok(()), Ok(()), Ok(()), Ok(())]);
        assert_eq!(
            refused,
            [
                Err((
                    "owns-a-subtree",
                    r#"the step "Big task" of t_0000000000000001 owns the subtree t_0000000000000002, so its pointer takes no t_0000000000000003"#.to_owned()
                )),
                Err((
                    "owns-a-subtree",
                    r#"the step "Big task" of t_0000000000000001 owns the subtree t_0000000000000002, so its pointer is not cleared"#.to_owned()
                )),
            ]
        );
    }

    #[test]
    fn a_step_that_opens_a_tree_takes_no_mark_from_its_owner_and_a_subtrees_owner_none_from_a_reader()
     {
        let account = account(None);
        let writes = StepWrites::new(&account, TreeId::new("t_0000000000000001").unwrap());
        let owner = AccountId::new("John Doe");
        let reader = AccountId::new("Jane Roe");
        let steps = ["Opener", "Big task", "Small task"].map(|step| StepId::new(step).unwrap());

        let owners = steps.clone().map(|step| {
            writes
                .refuse_mark(&owner, &step)
                .map_err(|refusal| (refusal.code(), refusal.to_string()))
        });
        let readers = steps.map(|step| {
            writes
                .refuse_mark(&reader, &step)
                .map_err(|refusal| (refusal.code(), refusal.to_string()))
        });

        assert_eq!(
            owners,
            [
                Err((
                    "opens-a-tree",
                    r#"the step "Opener" of t_0000000000000001 opens t_0000000000000003: it is complete when that roadmap is, and takes no mark"#.to_owned()
                )),
                Err((
                    "opens-a-tree",
                    r#"the step "Big task" of t_0000000000000001 opens t_0000000000000002: it is complete when that roadmap is, and takes no mark"#.to_owned()
                )),
                Ok(()),
            ]
        );
        assert_eq!(
            readers,
            [
                Ok(()),
                Err((
                    "opens-a-tree",
                    r#"the step "Big task" of t_0000000000000001 owns the subtree t_0000000000000002: it shows its owner's progress on that subtree and takes no mark of its own"#.to_owned()
                )),
                Ok(()),
            ]
        );
    }
}
