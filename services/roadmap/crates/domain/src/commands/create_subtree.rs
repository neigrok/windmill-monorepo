use crate::changes::{Change, Changes};
use crate::errors::CommandRefusal;
use crate::ids::{StepId, TreeId};
use crate::plans::planned::BornLegend;
use crate::records::{Life, Meta, Parent, Step, Tree, Visibility};
use crate::roadmap::Roadmap;
use crate::rules::writes::subtree_depth;

// Whether the id a call proposes for a new tree names no record yet, alive, dead or spent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProposedId {
    Free,
    Taken,
}

// `roadmap.createSubtree {tree, root, step, subtree}`: the holder `tree` under `root`, its `step`, and the `subtree` the
// caller proposes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planting {
    tree: TreeId,
    root: TreeId,
    step: StepId,
    subtree: TreeId,
}

// The replay rule's answer: the subtree the step already owns, and the step's revival where it is dead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replayed {
    owned: TreeId,
    changes: Changes,
}

impl Replayed {
    pub fn new(owned: TreeId, changes: Changes) -> Replayed {
        Replayed { owned, changes }
    }

    pub fn owned(&self) -> TreeId {
        self.owned
    }

    pub fn changes(&self) -> &Changes {
        &self.changes
    }
}

impl Planting {
    pub fn new(tree: TreeId, root: TreeId, step: StepId, subtree: TreeId) -> Planting {
        Planting {
            tree,
            root,
            step,
            subtree,
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn root(&self) -> TreeId {
        self.root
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

    // Step 1, the replay rule: an alive tree placed at the step, the least id when several, answers, the step revived
    // where it is dead.
    pub fn replay(&self, trees: &[Tree], step: Option<&Step>) -> Option<Replayed> {
        let place = self.place();
        let owned = trees
            .iter()
            .filter(|tree| tree.present() && tree.parent() == Some(&place))
            .map(Tree::id)
            .min()?;

        let mut changes = Changes::default();
        if step.is_some_and(|step| !step.present()) {
            changes.add(Change::StepRevived {
                tree: self.tree,
                step: self.step.clone(),
            });
        }

        Some(Replayed::new(owned, changes))
    }

    // Steps 2 to 6 on the holder's meta, its step and the owner's pointer on the step.
    pub fn create(
        &self,
        holder: &Roadmap,
        proposed: ProposedId,
    ) -> Result<Changes, CommandRefusal> {
        if holder.step(&self.step).is_none() {
            return Err(CommandRefusal::UnknownStep {
                tree: self.tree,
                step: self.step.clone(),
            });
        }

        subtree_depth(holder, &self.step)?;

        self.plant(holder, proposed)
    }

    // Steps 5 and 6: the root the call names, the id it proposes, then the subtree, its meta and genesis kinds, and the
    // step's `branch`, reviving the step where it is dead.
    pub fn plant(&self, holder: &Roadmap, proposed: ProposedId) -> Result<Changes, CommandRefusal> {
        let meta = holder.meta();
        let root = meta.and_then(Meta::root).unwrap_or(self.tree);
        if self.root != root {
            return Err(CommandRefusal::RootMismatch {
                tree: self.tree,
                named: self.root,
                root,
            });
        }

        match proposed {
            ProposedId::Free => {}
            ProposedId::Taken => {
                return Err(CommandRefusal::TreeIdTaken {
                    subtree: self.subtree,
                });
            }
        }

        let Some(step) = holder.step(&self.step) else {
            return Err(CommandRefusal::UnknownStep {
                tree: self.tree,
                step: self.step.clone(),
            });
        };

        let place = self.place();
        let mut changes = Changes::new(vec![
            Change::RoadmapPlanted {
                tree: self.subtree,
                place: place.clone(),
            },
            Change::MetaPlanted {
                tree: self.subtree,
                root: self.root,
                place,
                depth: meta.map_or(0, Meta::depth) + 1,
                reach: meta.map_or(Visibility::Private, Meta::reach),
            },
        ]);

        for kind in BornLegend::genesis().kind_writes().kinds().writes() {
            changes.add(Change::KindPlanted {
                tree: self.subtree,
                kind: kind.record().clone(),
            });
        }

        changes.add(Change::BranchWritten {
            tree: self.tree,
            step: self.step.clone(),
            branch: Some(self.subtree),
        });
        if !step.present() {
            changes.add(Change::StepRevived {
                tree: self.tree,
                step: self.step.clone(),
            });
        }

        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use crate::errors::Refusal;
    use crate::ids::{FracKey, KindId};
    use crate::records::{Hue, Kind, Pointer};
    use crate::time::RecordStamp;

    use super::*;

    fn tree(id: u64) -> TreeId {
        TreeId::new(&format!("t_{id:016x}")).unwrap()
    }

    fn step(id: &str) -> Step {
        Step::new(
            StepId::new(id).unwrap(),
            RecordStamp::Unstamped,
            FracKey::new("a0"),
        )
    }

    fn planting() -> Planting {
        Planting::new(tree(1), tree(1), StepId::new("Big task").unwrap(), tree(2))
    }

    fn holder(meta: Option<Meta>, steps: Vec<Step>, pointers: Vec<Pointer>) -> Roadmap {
        Roadmap::new(tree(1), meta, steps, vec![], vec![], vec![], pointers).unwrap()
    }

    fn genesis(tree: TreeId) -> Vec<Change> {
        let kinds = [
            ("build", Hue::Terracotta, "Build", "Things you make", "a0"),
            ("learn", Hue::Olive, "Learn", "Things you figure out", "a1"),
            (
                "milestone",
                Hue::Gold,
                "Milestone",
                "Moments that matter",
                "a2",
            ),
        ];
        kinds
            .into_iter()
            .map(|(id, hue, label, description, ord)| Change::KindPlanted {
                tree,
                kind: Kind::new(
                    KindId::new(id).unwrap(),
                    RecordStamp::Unstamped,
                    FracKey::new(ord),
                )
                .with_hue(hue)
                .with_label(label.to_owned())
                .with_description(description.to_owned()),
            })
            .collect()
    }

    #[test]
    fn the_least_alive_subtree_at_the_step_answers_and_a_dead_step_revives() {
        let place = planting().place();
        let trees = [
            Tree::new(tree(5), Some(place.clone())),
            Tree::new(tree(3), Some(place.clone())),
            Tree::new(tree(2), Some(place.clone())).with_present(false),
            Tree::new(tree(4), None),
        ];

        let replayed = planting().replay(&trees, Some(&step("Big task").with_present(false)));

        let revived = Changes::new(vec![Change::StepRevived {
            tree: tree(1),
            step: StepId::new("Big task").unwrap(),
        }]);
        assert_eq!(replayed, Some(Replayed::new(tree(3), revived)));
    }

    #[test]
    fn a_step_that_owns_no_alive_subtree_has_no_replay() {
        let place = planting().place();
        let trees = [Tree::new(tree(2), Some(place)).with_present(false)];

        assert_eq!(planting().replay(&trees, Some(&step("Big task"))), None);
    }

    #[test]
    fn a_subtree_plants_its_record_meta_genesis_kinds_and_the_step_branch() {
        let meta = Meta::new("Original entity".to_owned())
            .with_root(Some(tree(1)))
            .with_depth(2)
            .with_reach(Visibility::Public);
        let holder = holder(
            Some(meta),
            vec![step("Big task").with_present(false)],
            vec![],
        );

        let changes = planting().create(&holder, ProposedId::Free).unwrap();

        let place = planting().place();
        let mut expected = vec![
            Change::RoadmapPlanted {
                tree: tree(2),
                place: place.clone(),
            },
            Change::MetaPlanted {
                tree: tree(2),
                root: tree(1),
                place,
                depth: 3,
                reach: Visibility::Public,
            },
        ];
        expected.extend(genesis(tree(2)));
        expected.push(Change::BranchWritten {
            tree: tree(1),
            step: StepId::new("Big task").unwrap(),
            branch: Some(tree(2)),
        });
        expected.push(Change::StepRevived {
            tree: tree(1),
            step: StepId::new("Big task").unwrap(),
        });
        assert_eq!(changes.changes(), expected.as_slice());
    }

    #[test]
    fn create_refuses_in_the_law_order() {
        let missing = holder(None, vec![], vec![]);
        let opened = holder(
            None,
            vec![step("Big task")],
            vec![Pointer::new(
                StepId::new("Big task").unwrap(),
                tree(9),
                RecordStamp::Unstamped,
            )],
        );
        let deepest = holder(
            Some(Meta::new(String::new()).with_depth(8)),
            vec![step("Big task")],
            vec![],
        );
        let elsewhere = holder(
            Some(Meta::new(String::new()).with_root(Some(tree(7)))),
            vec![step("Big task")],
            vec![],
        );
        let open = holder(None, vec![step("Big task")], vec![]);

        let refusals = [
            planting().create(&missing, ProposedId::Taken),
            planting().create(&opened, ProposedId::Taken),
            planting().create(&deepest, ProposedId::Taken),
            planting().create(&elsewhere, ProposedId::Taken),
            planting().create(&open, ProposedId::Taken),
        ];

        let big_task = StepId::new("Big task").unwrap();
        assert_eq!(
            refusals,
            [
                Err(CommandRefusal::UnknownStep {
                    tree: tree(1),
                    step: big_task.clone(),
                }),
                Err(CommandRefusal::Rule(Refusal::StepOpensATree {
                    tree: tree(1),
                    step: big_task,
                    opens: tree(9),
                })),
                Err(CommandRefusal::Rule(Refusal::DepthLimit {
                    holder: tree(1),
                    depth: 9,
                    limit: 8,
                })),
                Err(CommandRefusal::RootMismatch {
                    tree: tree(1),
                    named: tree(1),
                    root: tree(7),
                }),
                Err(CommandRefusal::TreeIdTaken { subtree: tree(2) }),
            ]
        );
    }

    #[test]
    fn plant_checks_neither_the_pointer_nor_the_depth() {
        let holder = holder(
            Some(Meta::new(String::new()).with_depth(8)),
            vec![step("Big task")],
            vec![Pointer::new(
                StepId::new("Big task").unwrap(),
                tree(9),
                RecordStamp::Unstamped,
            )],
        );

        let changes = planting().plant(&holder, ProposedId::Free).unwrap();

        let depths: Vec<usize> = changes
            .changes()
            .iter()
            .filter_map(|change| {
                let Change::MetaPlanted { depth, .. } = change else {
                    return None;
                };
                Some(*depth)
            })
            .collect();
        assert_eq!(depths, [9]);
    }
}
