use crate::account::{Account, Standing};
use crate::errors::{PlanError, PlanRefusal};
use crate::ids::{IdSeed, StepId, TreeId};
use crate::plans::planned::{BornLegend, Caller, Grant};
use crate::records::{Life, Parent};
use crate::rules::writes::subtree_depth;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSubtree {
    step: StepId,
    legend: Option<BornLegend>,
}

impl NewSubtree {
    pub fn new(step: StepId) -> NewSubtree {
        NewSubtree { step, legend: None }
    }

    pub fn with_legend(self, legend: BornLegend) -> NewSubtree {
        NewSubtree {
            legend: Some(legend),
            ..self
        }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn legend(&self) -> Option<&BornLegend> {
        self.legend.as_ref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Planting {
    Planted,
    AlreadyOwned,
    AlreadyOwnedKindsUnplanted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtreeCreated {
    subtree: TreeId,
    root: TreeId,
    parent: Parent,
    depth: usize,
    planting: Planting,
}

impl SubtreeCreated {
    pub fn new(
        subtree: TreeId,
        root: TreeId,
        parent: Parent,
        depth: usize,
        planting: Planting,
    ) -> SubtreeCreated {
        SubtreeCreated {
            subtree,
            root,
            parent,
            depth,
            planting,
        }
    }

    pub fn subtree(&self) -> TreeId {
        self.subtree
    }

    pub fn root(&self) -> TreeId {
        self.root
    }

    pub fn parent(&self) -> &Parent {
        &self.parent
    }

    pub fn depth(&self) -> usize {
        self.depth
    }

    pub fn planting(&self) -> Planting {
        self.planting
    }

    // A planting its request stored, placed as the holder stands now: a resend's answer once its plan refuses.
    pub fn stored(
        account: &Account,
        holder: TreeId,
        new_subtree: &NewSubtree,
        subtree: TreeId,
        created: bool,
    ) -> Option<SubtreeCreated> {
        let Standing::Stands { root, depth } = account.standing(holder) else {
            return None;
        };

        let place = Parent::new(holder, new_subtree.step().clone());
        let planting = match (created, new_subtree.legend()) {
            (true, Some(_) | None) => Planting::Planted,
            (false, Some(_)) => Planting::AlreadyOwnedKindsUnplanted,
            (false, None) => Planting::AlreadyOwned,
        };
        Some(SubtreeCreated::new(
            subtree,
            root,
            place,
            depth + 1,
            planting,
        ))
    }
}

// Where a new subtree goes under its step, or the one the step owns already; the planting itself writes it whole.
pub fn plan(
    account: &Account,
    caller: &Caller,
    seed: &IdSeed,
    holder: TreeId,
    new_subtree: &NewSubtree,
) -> Result<SubtreeCreated, PlanError> {
    caller.require(Grant::Write)?;
    let roadmap = caller.writable_roadmap(account, holder)?;
    let Standing::Stands {
        root,
        depth: holder_depth,
    } = account.standing(holder)
    else {
        return Err(PlanError::NoSuchTree { tree: holder });
    };

    let step = new_subtree.step();
    if !roadmap.step(step).is_some_and(|held| held.present()) {
        return Err(PlanError::Refused(PlanRefusal::StepGone {
            tree: holder,
            step: step.clone(),
        }));
    }
    let place = Parent::new(holder, step.clone());

    if let Some(owned) = account.owned_subtree(holder, step) {
        let planting = match new_subtree.legend() {
            Some(_) => Planting::AlreadyOwnedKindsUnplanted,
            None => Planting::AlreadyOwned,
        };
        return Ok(SubtreeCreated::new(
            owned,
            root,
            place,
            holder_depth + 1,
            planting,
        ));
    }

    let depth = subtree_depth(roadmap, step).map_err(PlanError::from)?;
    let subtree = seed.tree();
    if account.tree(subtree).is_some() {
        return Err(PlanError::TreeIdTaken { tree: subtree });
    }

    Ok(SubtreeCreated::new(
        subtree,
        root,
        place,
        depth,
        Planting::Planted,
    ))
}

#[cfg(test)]
mod tests {
    use crate::errors::Refusal;
    use crate::ids::{AccountId, Entropy, FracKey, KindId, RequestId};
    use crate::intent::{AccountWrites, TreeRegister, Write, Writes};
    use crate::plans::planned::SentKind;
    use crate::records::{Branch, Hue, Meta, Pointer, Step, Tree, Visibility};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;

    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn tree(id: &str) -> TreeId {
        TreeId::new(id).unwrap()
    }

    fn john_doe() -> Caller {
        Caller::new(AccountId::new("John Doe"), &[Grant::Read, Grant::Write])
    }

    fn seed() -> IdSeed {
        IdSeed::new(
            &AccountId::new("John Doe"),
            Some(&RequestId::new("req-1").unwrap()),
            Entropy::new([0; 16]),
        )
    }

    fn account(holder_depth: usize) -> Account {
        let root = tree("t_0000000000000001");
        let owned = tree("t_0000000000000002");
        let other = tree("t_0000000000000003");
        let new_step =
            |id: &str| Step::new(step(id), RecordStamp::Unstamped).with_ord(FracKey::new("a0"));

        let steps = vec![
            new_step("Big task"),
            new_step("Owner task").with_branch(Some(Branch::new(owned, RecordStamp::Unstamped))),
            new_step("Opener task"),
            new_step("Lost task").with_present(false),
        ];
        let root_meta = Meta::new("Original".to_owned())
            .with_depth(holder_depth)
            .with_reach(Visibility::Public);
        let pointers = vec![Pointer::new(
            step("Opener task"),
            other,
            RecordStamp::Unstamped,
        )];
        let held = Roadmap::new(
            root,
            Some(root_meta),
            steps,
            vec![],
            vec![],
            vec![],
            pointers,
        );

        let below = Roadmap::new(
            owned,
            Some(Meta::new(String::new())),
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        );
        let elsewhere = Roadmap::new(
            other,
            Some(Meta::new("Other".to_owned())),
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        );

        Account::new(
            AccountId::new("John Doe"),
            vec![
                Tree::new(root, None),
                Tree::new(owned, Some(Parent::new(root, step("Owner task")))),
                Tree::new(other, None),
            ],
            vec![held.unwrap(), below.unwrap(), elsewhere.unwrap()],
        )
        .unwrap()
    }

    #[test]
    fn a_subtree_is_placed_one_level_below_its_holder_and_a_step_that_owns_one_answers_it() {
        let root = tree("t_0000000000000001");
        let owned = tree("t_0000000000000002");
        let subtree = tree("t_70d118f439e6708f");
        let legend =
            BornLegend::new(vec![SentKind::new(KindId::new("rest").unwrap(), Hue::Sky)]).unwrap();
        let fresh = NewSubtree::new(step("Big task"));
        let fresh_with_kinds = NewSubtree::new(step("Big task")).with_legend(legend.clone());
        let resent = NewSubtree::new(step("Owner task"));
        let resent_with_kinds = NewSubtree::new(step("Owner task")).with_legend(legend);

        let planned = [
            plan(&account(0), &john_doe(), &seed(), root, &fresh),
            plan(&account(3), &john_doe(), &seed(), root, &fresh_with_kinds),
            plan(&account(0), &john_doe(), &seed(), root, &resent),
            plan(&account(0), &john_doe(), &seed(), root, &resent_with_kinds),
        ];

        let big_task = Parent::new(root, step("Big task"));
        let owner_task = Parent::new(root, step("Owner task"));
        assert_eq!(
            planned,
            [
                Ok(SubtreeCreated::new(
                    subtree,
                    root,
                    big_task.clone(),
                    1,
                    Planting::Planted
                )),
                Ok(SubtreeCreated::new(
                    subtree,
                    root,
                    big_task,
                    4,
                    Planting::Planted
                )),
                Ok(SubtreeCreated::new(
                    owned,
                    root,
                    owner_task.clone(),
                    1,
                    Planting::AlreadyOwned
                )),
                Ok(SubtreeCreated::new(
                    owned,
                    root,
                    owner_task,
                    1,
                    Planting::AlreadyOwnedKindsUnplanted
                )),
            ]
        );
    }

    #[test]
    fn a_subtree_is_refused_under_a_gone_step_a_step_that_opens_a_tree_past_the_depth_and_on_a_held_id()
     {
        let root = tree("t_0000000000000001");
        let under = |id: &str| NewSubtree::new(step(id));
        let held = tree("t_70d118f439e6708f");
        let mut held_tree = AccountWrites::default();
        held_tree.add_tree(Write::new(
            Tree::new(held, None).with_present(false),
            &[TreeRegister::Life],
        ));
        let holding = account(0).with_writes(&Writes::default().with_account(held_tree));

        let refused = [
            plan(&account(0), &john_doe(), &seed(), root, &under("Lost task")),
            plan(
                &account(0),
                &john_doe(),
                &seed(),
                root,
                &under("Absent task"),
            ),
            plan(
                &account(0),
                &john_doe(),
                &seed(),
                root,
                &under("Opener task"),
            ),
            plan(&account(8), &john_doe(), &seed(), root, &under("Big task")),
            plan(&holding, &john_doe(), &seed(), root, &under("Big task")),
        ];

        assert_eq!(
            refused,
            [
                Err(PlanError::Refused(PlanRefusal::StepGone {
                    tree: root,
                    step: step("Lost task")
                })),
                Err(PlanError::Refused(PlanRefusal::StepGone {
                    tree: root,
                    step: step("Absent task")
                })),
                Err(PlanError::Refused(PlanRefusal::Rule(
                    Refusal::StepOpensATree {
                        tree: root,
                        step: step("Opener task"),
                        opens: tree("t_0000000000000003")
                    }
                ))),
                Err(PlanError::Refused(PlanRefusal::Rule(Refusal::DepthLimit {
                    holder: root,
                    depth: 9,
                    limit: 8
                }))),
                Err(PlanError::TreeIdTaken { tree: held }),
            ]
        );
    }
}
