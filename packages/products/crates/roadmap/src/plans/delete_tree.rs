use std::collections::BTreeMap;

use crate::account::{Account, Standing};
use crate::errors::{PlanError, RootWrite};
use crate::ids::{StepId, TreeId};
use crate::intent::{AccountWrites, TreeRegister, Write, Writes};
use crate::plans::planned::{Caller, Grant, Planned};
use crate::roadmap::Roadmap;
use crate::rules::roadmap_death::RoadmapDeath;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadmapRemoval {
    roadmaps: Vec<TreeId>,
    subtrees: usize,
    steps: usize,
    removed: BTreeMap<TreeId, Vec<StepId>>,
}

impl RoadmapRemoval {
    pub fn new(account: &Account, roadmaps: Vec<TreeId>) -> RoadmapRemoval {
        let branch: Vec<TreeId> = account
            .trees()
            .into_iter()
            .map(|tree| tree.id())
            .filter(|&tree| {
                matches!(account.standing(tree), Standing::Stands { root, .. } if roadmaps.contains(&root))
            })
            .collect();
        let subtrees = branch.iter().filter(|tree| !roadmaps.contains(tree)).count();
        let steps = branch
            .iter()
            .filter_map(|&tree| account.roadmap(tree))
            .map(Roadmap::present_steps)
            .sum();

        let death = RoadmapDeath::new(account.branches(), account.roadmaps());
        let ended = death.ended(&roadmaps);
        let mut removed: BTreeMap<TreeId, Vec<StepId>> = BTreeMap::new();
        for opener in death.openers(&ended, None) {
            removed.entry(opener.tree()).or_default().push(opener.step().clone());
        }

        RoadmapRemoval {
            roadmaps,
            subtrees,
            steps,
            removed,
        }
    }

    pub fn roadmaps(&self) -> &[TreeId] {
        &self.roadmaps
    }

    pub fn subtrees(&self) -> usize {
        self.subtrees
    }

    pub fn steps(&self) -> usize {
        self.steps
    }

    pub fn removed(&self) -> &BTreeMap<TreeId, Vec<StepId>> {
        &self.removed
    }
}

pub fn plan(
    account: Account,
    caller: &Caller,
    tree: TreeId,
) -> Result<Planned<RoadmapRemoval>, PlanError> {
    caller.require(Grant::Delete)?;
    let record = caller.owned_tree(&account, tree)?;

    account.branches().refuse_subtree(record, RootWrite::Deletion).map_err(PlanError::from)?;

    let mut account_writes = AccountWrites::default();
    account_writes.add_tree(Write::new(
        record.clone().with_present(false),
        &[TreeRegister::Life],
    ));

    let removal = RoadmapRemoval::new(&account, vec![tree]);
    let counted = account.roadmaps().into_iter().map(Roadmap::tree).collect();
    let planned = Planned::new(Writes::default().with_account(account_writes), removal);
    Ok(planned.with_counted(counted))
}

#[cfg(test)]
mod tests {
    use crate::errors::{PlanRefusal, Refusal};
    use crate::ids::{AccountId, FracKey};
    use crate::records::{Branch, Life, Meta, Parent, Pointer, Step, Tree, Visibility};
    use crate::time::RecordStamp;

    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn tree(id: &str) -> TreeId {
        TreeId::new(id).unwrap()
    }

    fn account() -> Account {
        let root = tree("t_0000000000000001");
        let subtree = tree("t_0000000000000002");
        let other = tree("t_0000000000000003");
        let hidden = tree("t_0000000000000004");
        let new_step =
            |id: &str| Step::new(step(id), RecordStamp::Unstamped).with_ord(FracKey::new("a0"));
        let opening =
            |id: &str, opens: TreeId| Pointer::new(step(id), opens, RecordStamp::Unstamped);

        let owning =
            new_step("Big task").with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped)));
        let root_meta = Meta::new("Original".to_owned()).with_reach(Visibility::Public);
        let held = Roadmap::new(
            root,
            Some(root_meta),
            vec![owning, new_step("Small task")],
            vec![],
            vec![],
            vec![],
            vec![],
        );

        let below = Roadmap::new(
            subtree,
            Some(Meta::new(String::new())),
            vec![new_step("Inner task"), new_step("Sibling task")],
            vec![],
            vec![],
            vec![],
            vec![opening("Inner task", root)],
        );

        let lost = Step::new(step("Lost task"), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_present(false);
        let opener = Roadmap::new(
            other,
            Some(Meta::new("Other".to_owned())),
            vec![
                new_step("To root"),
                new_step("To subtree"),
                new_step("Owns and opens")
                    .with_branch(Some(Branch::new(hidden, RecordStamp::Unstamped))),
                lost,
                new_step("Elsewhere"),
            ],
            vec![],
            vec![],
            vec![],
            vec![
                opening("To root", root),
                opening("To subtree", subtree),
                opening("Owns and opens", root),
                opening("Lost task", root),
            ],
        );

        let under_dead_step = Roadmap::new(
            hidden,
            Some(Meta::new(String::new())),
            vec![new_step("In")],
            vec![],
            vec![],
            vec![],
            vec![opening("In", subtree)],
        );

        Account::new(
            AccountId::new("John Doe"),
            vec![
                Tree::new(root, None),
                Tree::new(subtree, Some(Parent::new(root, step("Big task")))),
                Tree::new(other, None),
                Tree::new(hidden, Some(Parent::new(other, step("Lost task")))),
            ],
            vec![
                held.unwrap(),
                below.unwrap(),
                opener.unwrap(),
                under_dead_step.unwrap(),
            ],
        )
        .unwrap()
    }

    #[test]
    fn a_root_dies_alone_and_answers_its_branch_and_the_steps_elsewhere_that_open_it() {
        let root = tree("t_0000000000000001");
        let john_doe = Caller::new(AccountId::new("John Doe"), &[Grant::Read, Grant::Delete]);

        let planned = plan(account(), &john_doe, root).unwrap();

        let removed: Vec<(TreeId, Vec<&str>)> = planned
            .receipt()
            .removed()
            .iter()
            .map(|(&tree, steps)| (tree, steps.iter().map(StepId::as_str).collect()))
            .collect();
        let deaths: Vec<(TreeId, bool)> = planned
            .writes()
            .account()
            .trees()
            .writes()
            .into_iter()
            .map(|write| (write.record().id(), write.record().present()))
            .collect();

        assert_eq!(deaths, [(root, false)]);
        assert_eq!(planned.receipt().roadmaps(), [root]);
        assert_eq!(
            (planned.receipt().subtrees(), planned.receipt().steps()),
            (1, 4)
        );
        assert_eq!(
            removed,
            [
                (tree("t_0000000000000003"), vec!["To root", "To subtree"]),
                (tree("t_0000000000000004"), vec!["In"]),
            ]
        );
    }

    #[test]
    fn a_delete_is_refused_without_the_grant_for_a_subtree_for_a_reader_and_for_a_dead_tree() {
        let root = tree("t_0000000000000001");
        let subtree = tree("t_0000000000000002");
        let john_doe = Caller::new(AccountId::new("John Doe"), &[Grant::Read, Grant::Delete]);
        let jane_doe = Caller::new(AccountId::new("Jane Doe"), &[Grant::Read, Grant::Delete]);
        let writer = Caller::new(AccountId::new("John Doe"), &[Grant::Read, Grant::Write]);
        let deleted = plan(account(), &john_doe, root).unwrap();
        let dead = account().with_writes(deleted.writes());

        let refused = [
            plan(account(), &writer, root).map(|_| ()),
            plan(account(), &john_doe, subtree).map(|_| ()),
            plan(account(), &jane_doe, root).map(|_| ()),
            plan(dead, &john_doe, root).map(|_| ()),
        ];

        assert_eq!(
            refused,
            [
                Err(PlanError::NotGranted {
                    grant: Grant::Delete
                }),
                Err(PlanError::Refused(PlanRefusal::Rule(Refusal::NotARoot {
                    tree: subtree,
                    place: Parent::new(root, step("Big task")),
                    root,
                    write: RootWrite::Deletion,
                }))),
                Err(PlanError::Forbidden {
                    tree: root,
                    owner: AccountId::new("John Doe"),
                    writer: AccountId::new("Jane Doe"),
                }),
                Err(PlanError::NoSuchTree { tree: root }),
            ]
        );
    }
}
