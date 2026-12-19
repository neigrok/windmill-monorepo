use crate::account::{Account, Standing};
use crate::errors::{PlanError, PlanRefusal};
use crate::ids::{IdSeed, StepId, TreeId};
use crate::intent::{
    AccountWrites, MetaRegister, OverlayWrites, RoadmapWrites, StepRegister, TreeRegister, Write,
    Writes,
};
use crate::plans::planned::{BornLegend, Caller, Grant, Planned};
use crate::records::{Branch, Life, Meta, Parent, Tree, Visibility};
use crate::rules::writes::subtree_depth;
use crate::time::RecordStamp;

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

pub fn plan(
    account: &Account,
    caller: &Caller,
    seed: &IdSeed,
    holder: TreeId,
    new_subtree: &NewSubtree,
) -> Result<Planned<SubtreeCreated>, PlanError> {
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
    let Some(owning) = roadmap.step(step).filter(|held| held.present()) else {
        return Err(PlanError::Refused(PlanRefusal::StepGone {
            tree: holder,
            step: step.clone(),
        }));
    };
    let place = Parent::new(holder, step.clone());

    if let Some(owned) = account.owned_subtree(holder, step) {
        let planting = match new_subtree.legend() {
            Some(_) => Planting::AlreadyOwnedKindsUnplanted,
            None => Planting::AlreadyOwned,
        };

        let held = SubtreeCreated::new(owned, root, place, holder_depth + 1, planting);
        return Ok(Planned::new(Writes::default(), held));
    }

    let depth = subtree_depth(roadmap, step).map_err(PlanError::from)?;
    let subtree = seed.tree();
    if account.tree(subtree).is_some() {
        return Err(PlanError::TreeIdTaken { tree: subtree });
    }

    let mut account_writes = AccountWrites::default();
    account_writes.add_tree(Write::new(
        Tree::new(subtree, Some(place.clone())),
        &[TreeRegister::Life, TreeRegister::Parent],
    ));

    let mut holder_writes = RoadmapWrites::default();
    holder_writes.add_step(Write::new(
        owning.clone().with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped))),
        &[StepRegister::Branch],
    ));

    let reach = roadmap.meta().map_or(Visibility::Private, Meta::reach);
    let meta = Meta::new(String::new())
        .with_root(Some(root))
        .with_parent(Some(place.clone()))
        .with_depth(depth)
        .with_reach(reach);
    let legend = new_subtree.legend().cloned().unwrap_or_else(BornLegend::genesis);
    let mut subtree_writes = legend.kind_writes();
    subtree_writes.add_meta(Write::new(
        meta,
        &[
            MetaRegister::Root,
            MetaRegister::Parent,
            MetaRegister::Depth,
            MetaRegister::Reach,
        ],
    ));

    let writes = Writes::new(holder, holder_writes, OverlayWrites::default())
        .merge(Writes::new(
            subtree,
            subtree_writes,
            OverlayWrites::default(),
        ))
        .with_account(account_writes);
    let created = SubtreeCreated::new(subtree, root, place, depth, Planting::Planted);
    Ok(Planned::new(writes, created))
}

#[cfg(test)]
mod tests {
    use crate::errors::Refusal;
    use crate::ids::{AccountId, Entropy, FracKey, KindId, RequestId};
    use crate::intent::KindRegister;
    use crate::plans::planned::SentKind;
    use crate::records::{Hue, Pointer, Step};
    use crate::roadmap::Roadmap;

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
    fn a_subtree_is_planted_under_a_step_with_the_genesis_legend_and_the_holders_reach() {
        let root = tree("t_0000000000000001");
        let subtree = tree("t_70d118f439e6708f");
        let place = Parent::new(root, step("Big task"));

        let planned = plan(
            &account(0),
            &john_doe(),
            &seed(),
            root,
            &NewSubtree::new(step("Big task")),
        )
        .unwrap();

        let after = account(0).with_writes(planned.writes());
        let branch = planned
            .writes()
            .roadmap(root)
            .and_then(|writes| writes.steps().get(&step("Big task")))
            .map(|write| {
                (
                    write.record().branch().map(Branch::tree),
                    write.registers().len(),
                )
            });
        let meta = planned.writes().roadmap(subtree).and_then(RoadmapWrites::meta);
        let kinds: Vec<&str> = planned
            .writes()
            .roadmap(subtree)
            .into_iter()
            .flat_map(|writes| writes.kinds().writes())
            .map(|write| write.record().id().as_str())
            .collect();

        assert_eq!(
            planned.receipt(),
            &SubtreeCreated::new(subtree, root, place.clone(), 1, Planting::Planted)
        );
        assert_eq!(
            planned.writes().account().trees().get(&subtree),
            Some(&Write::new(
                Tree::new(subtree, Some(place.clone())),
                &[TreeRegister::Life, TreeRegister::Parent]
            ))
        );
        assert_eq!(branch, Some((Some(subtree), 1)));
        assert_eq!(
            meta,
            Some(&Write::new(
                Meta::new(String::new())
                    .with_root(Some(root))
                    .with_parent(Some(place))
                    .with_depth(1)
                    .with_reach(Visibility::Public),
                &[
                    MetaRegister::Root,
                    MetaRegister::Parent,
                    MetaRegister::Depth,
                    MetaRegister::Reach,
                ]
            ))
        );
        assert_eq!(kinds, ["build", "learn", "milestone"]);
        assert_eq!(
            after.roadmap(subtree).and_then(Roadmap::meta).map(|meta| (
                meta.root(),
                meta.parent().map(Parent::step),
                meta.depth(),
                meta.reach()
            )),
            Some((Some(root), Some(&step("Big task")), 1, Visibility::Public))
        );
        assert_eq!(after.standing(subtree), Standing::Stands { root, depth: 1 });
        assert_eq!(after.title(subtree), Some(""));
    }

    #[test]
    fn a_sent_legend_is_planted_alone_and_a_step_that_owns_a_subtree_answers_it_writing_nothing() {
        let root = tree("t_0000000000000001");
        let owned = tree("t_0000000000000002");
        let legend =
            BornLegend::new(vec![SentKind::new(KindId::new("rest").unwrap(), Hue::Sky)]).unwrap();
        let fresh = NewSubtree::new(step("Big task")).with_legend(legend.clone());
        let resent = NewSubtree::new(step("Owner task"));
        let resent_with_kinds = NewSubtree::new(step("Owner task")).with_legend(legend);

        let planted = plan(&account(0), &john_doe(), &seed(), root, &fresh).unwrap();
        let answered = plan(&account(0), &john_doe(), &seed(), root, &resent).unwrap();
        let unplanted = plan(&account(0), &john_doe(), &seed(), root, &resent_with_kinds).unwrap();

        let kinds: Vec<(&str, Vec<KindRegister>)> = planted
            .writes()
            .roadmap(planted.receipt().subtree())
            .into_iter()
            .flat_map(|writes| writes.kinds().writes())
            .map(|write| {
                (
                    write.record().id().as_str(),
                    write.registers().iter().copied().collect(),
                )
            })
            .collect();
        let place = Parent::new(root, step("Owner task"));

        assert_eq!(
            kinds,
            [(
                "rest",
                vec![
                    KindRegister::Life,
                    KindRegister::Hue,
                    KindRegister::Label,
                    KindRegister::Description,
                    KindRegister::Ord,
                ]
            )]
        );
        assert_eq!(
            answered.receipt(),
            &SubtreeCreated::new(owned, root, place.clone(), 1, Planting::AlreadyOwned)
        );
        assert_eq!(
            unplanted.receipt(),
            &SubtreeCreated::new(owned, root, place, 1, Planting::AlreadyOwnedKindsUnplanted)
        );
        assert_eq!(
            [answered.writes().is_empty(), unplanted.writes().is_empty()],
            [true, true]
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
            plan(&account(0), &john_doe(), &seed(), root, &under("Lost task")).map(|_| ()),
            plan(
                &account(0),
                &john_doe(),
                &seed(),
                root,
                &under("Absent task"),
            )
            .map(|_| ()),
            plan(
                &account(0),
                &john_doe(),
                &seed(),
                root,
                &under("Opener task"),
            )
            .map(|_| ()),
            plan(&account(8), &john_doe(), &seed(), root, &under("Big task")).map(|_| ()),
            plan(&holding, &john_doe(), &seed(), root, &under("Big task")).map(|_| ()),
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
