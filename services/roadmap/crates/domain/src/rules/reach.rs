use std::collections::{BTreeMap, BTreeSet};

use crate::branches::Branches;
use crate::changes::{Change, Changes};
use crate::closed_roadmaps::ClosedRoots;
use crate::ids::TreeId;
use crate::records::{Life, LifeChange, Meta, Parent, Step, Touched, Tree, Visibility};
use crate::roadmap::Roadmap;

pub struct Reach<'a> {
    branches: &'a Branches,
    roadmaps: BTreeMap<TreeId, &'a Roadmap>,
    closed: &'a ClosedRoots,
}

impl<'a> Reach<'a> {
    pub fn new(
        branches: &'a Branches,
        roadmaps: &'a [Roadmap],
        closed: &'a ClosedRoots,
    ) -> Reach<'a> {
        Reach {
            branches,
            roadmaps: roadmaps.iter().map(|roadmap| (roadmap.tree(), roadmap)).collect(),
            closed,
        }
    }

    // The places whose step came or went.
    pub fn flipped_steps(touched: &[(TreeId, Touched<Step>)]) -> Vec<Parent> {
        let flipped = touched.iter().filter(|(_, step)| match step.life_change() {
            LifeChange::Came(_) | LifeChange::Went(_) => true,
            LifeChange::Stayed { .. } | LifeChange::Absent => false,
        });
        let place = |(tree, step): &(TreeId, Touched<Step>)| {
            let step = step.after().or(step.before())?;
            Some(Parent::new(*tree, step.id().clone()))
        };
        flipped.filter_map(place).collect()
    }

    // The trees settling reads: a republished tree and those under it, each place's tree and those hanging from it.
    pub fn read_trees(
        branches: &Branches,
        republished: Option<TreeId>,
        places: &[Parent],
    ) -> BTreeSet<TreeId> {
        let under =
            republished.into_iter().flat_map(|tree| [tree].into_iter().chain(branches.under(tree)));
        let hanging = places
            .iter()
            .flat_map(|place| [place.tree()].into_iter().chain(branches.hanging_from(place)));
        under.chain(hanging).collect()
    }

    pub fn settle(&self, stored: &[Roadmap]) -> Changes {
        let stored_roadmaps: BTreeMap<TreeId, &Roadmap> =
            stored.iter().map(|roadmap| (roadmap.tree(), roadmap)).collect();

        // A closed root, one whose visibility its owner moved or whose reach a call wrote; a subtree has its holder's.
        let republished: BTreeMap<TreeId, Visibility> = self
            .roadmaps
            .values()
            .filter_map(|roadmap| {
                let tree = roadmap.tree();
                let is_root = self.branches.tree(tree).is_some_and(|tree| tree.parent().is_none());
                let meta = roadmap.meta().filter(|_| is_root)?;

                let stored_meta = stored_roadmaps.get(&tree).and_then(|stored| stored.meta());
                let stored_visibility = stored_meta.map_or(Visibility::Private, Meta::visibility);
                let stored_reach = stored_meta.map_or(Visibility::Private, Meta::reach);
                let moved = meta.visibility() != stored_visibility || meta.reach() != stored_reach;
                let republished = moved || self.closed.contains(tree);

                republished.then(|| (tree, self.closed.reach(tree, meta)))
            })
            .collect();

        let touched: Vec<(TreeId, Touched<Step>)> = self
            .roadmaps
            .values()
            .flat_map(|roadmap| {
                let stored_roadmap = stored_roadmaps.get(&roadmap.tree());
                roadmap.steps().iter().map(move |step| {
                    let stored_step = stored_roadmap.and_then(|held| held.step(step.id()));
                    (
                        roadmap.tree(),
                        Touched::new(stored_step.cloned(), Some(step.clone())),
                    )
                })
            })
            .collect();
        let flipped_steps = Reach::flipped_steps(&touched);

        let republished_subtrees: Vec<TreeId> =
            republished.keys().flat_map(|&root| self.branches.under(root)).collect();
        let flipped_subtrees: Vec<TreeId> =
            flipped_steps.iter().flat_map(|place| self.branches.hanging_from(place)).collect();
        let affected: BTreeSet<TreeId> = republished
            .keys()
            .copied()
            .chain(republished_subtrees)
            .chain(flipped_subtrees)
            .collect();
        let mut shallowest_first: Vec<TreeId> = affected.into_iter().collect();
        shallowest_first.sort_by_key(|&tree| (self.branches.depth(tree), tree));

        let held_reach = |tree: TreeId| {
            self.roadmaps
                .get(&tree)
                .and_then(|roadmap| roadmap.meta())
                .map_or(Visibility::Private, Meta::reach)
        };
        let mut settled: BTreeMap<TreeId, Visibility> = BTreeMap::new();
        let mut changes = Vec::new();
        for tree in shallowest_first {
            let place =
                self.branches.tree(tree).filter(|record| record.present()).and_then(Tree::parent);
            let holder_step =
                place.and_then(|place| self.roadmaps.get(&place.tree())?.step(place.step()));
            let stands = holder_step.is_some_and(Step::present);

            let reach = match (republished.get(&tree), place) {
                (Some(&reach), _) => reach,
                (None, Some(place)) if stands => {
                    settled.get(&place.tree()).copied().unwrap_or_else(|| held_reach(place.tree()))
                }
                (None, Some(_) | None) => Visibility::Private,
            };

            if reach != held_reach(tree) {
                changes.push(Change::ReachWritten { tree, reach });
            }
            settled.insert(tree, reach);
        }

        Changes::new(changes)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use proptest::test_runner::TestRunner;

    use crate::closed_roadmaps::ClosedRoadmap;
    use crate::ids::{AccountId, FracKey, StepId};
    use crate::intent::Revived;
    use crate::rules::writes::revive;
    use crate::time::{EpochMillis, RecordStamp};

    use super::*;

    fn roadmap(tree: TreeId, meta: Meta, steps: &[(&str, bool)]) -> Roadmap {
        let steps = steps
            .iter()
            .map(|&(id, present)| {
                Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped)
                    .with_ord(FracKey::new(id))
                    .with_present(present)
            })
            .collect();
        Roadmap::new(tree, Some(meta), steps, vec![], vec![], vec![], vec![]).unwrap()
    }

    #[test]
    fn a_step_that_came_or_went_reads_every_tree_hanging_from_it_and_a_republished_root_every_tree_under_it()
     {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let standing = TreeId::new("t_0000000000000002").unwrap();
        let below = TreeId::new("t_0000000000000003").unwrap();
        let elsewhere = TreeId::new("t_0000000000000004").unwrap();
        let place = |tree: TreeId, step: &str| Parent::new(tree, StepId::new(step).unwrap());
        let trees = [
            Tree::new(root, None),
            Tree::new(standing, Some(place(root, "Big task"))),
            Tree::new(below, Some(place(standing, "Small task"))),
            Tree::new(elsewhere, Some(place(root, "Other task"))),
        ];
        let branches = Branches::new(trees.iter().collect());
        let step = |id: &str, present: bool| {
            Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped).with_present(present)
        };
        let touched = [
            (
                root,
                Touched::new(Some(step("Big task", true)), Some(step("Big task", false))),
            ),
            (
                root,
                Touched::new(
                    Some(step("Other task", true)),
                    Some(step("Other task", true)),
                ),
            ),
            (standing, Touched::new(None, Some(step("New task", true)))),
            (standing, Touched::new(None, Some(step("Stillborn", false)))),
        ];

        let flipped = Reach::flipped_steps(&touched);
        let hanging = Reach::read_trees(&branches, None, &flipped);
        let republished = Reach::read_trees(&branches, Some(root), &[]);

        assert_eq!(
            flipped,
            [place(root, "Big task"), place(standing, "New task")]
        );
        assert_eq!(hanging, BTreeSet::from([root, standing, below]));
        assert_eq!(
            republished,
            BTreeSet::from([root, standing, below, elsewhere])
        );
    }

    #[test]
    fn a_root_made_public_writes_its_reach_down_every_subtree_that_stands() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let standing = TreeId::new("t_0000000000000002").unwrap();
        let hidden = TreeId::new("t_0000000000000003").unwrap();
        let below = TreeId::new("t_0000000000000004").unwrap();
        let place = |tree: TreeId, step: &str| Some(Parent::new(tree, StepId::new(step).unwrap()));
        let trees = [
            Tree::new(root, None),
            Tree::new(standing, place(root, "Big task")),
            Tree::new(hidden, place(root, "Gone task")),
            Tree::new(below, place(standing, "Small task")),
        ];
        let branches = Branches::new(trees.iter().collect());

        let roadmaps = |root_meta: Meta| {
            vec![
                roadmap(root, root_meta, &[("Big task", true), ("Gone task", false)]),
                roadmap(standing, Meta::new(String::new()), &[("Small task", true)]),
                roadmap(hidden, Meta::new(String::new()), &[]),
                roadmap(below, Meta::new(String::new()), &[]),
            ]
        };
        let stored = roadmaps(Meta::new("Original".to_owned()));
        let after = roadmaps(Meta::new("Original".to_owned()).with_visibility(Visibility::Public));

        let changes = Reach::new(&branches, &after, &ClosedRoots::default()).settle(&stored);

        assert_eq!(
            changes.changes(),
            [
                Change::ReachWritten {
                    tree: root,
                    reach: Visibility::Public,
                },
                Change::ReachWritten {
                    tree: standing,
                    reach: Visibility::Public,
                },
                Change::ReachWritten {
                    tree: below,
                    reach: Visibility::Public,
                },
            ]
        );
    }

    #[test]
    fn a_closed_root_stays_private_with_all_under_it_though_its_owner_shares_it_until_it_is_opened_again()
     {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let place = Parent::new(root, StepId::new("Big task").unwrap());
        let trees = [Tree::new(root, None), Tree::new(subtree, Some(place))];
        let branches = Branches::new(trees.iter().collect());

        let roadmaps = |visibility: Visibility, root_reach: Visibility, held: Visibility| {
            let root_meta =
                Meta::new("Original".to_owned()).with_visibility(visibility).with_reach(root_reach);
            vec![
                roadmap(root, root_meta, &[("Big task", true)]),
                roadmap(subtree, Meta::new(String::new()).with_reach(held), &[]),
            ]
        };
        let public = Visibility::Public;
        let private = Visibility::Private;
        let closed = ClosedRoadmap::new(root, AccountId::new("John Doe"), EpochMillis::new(1_000));
        let closed = ClosedRoots::new(&[closed]);
        let open = ClosedRoots::default();
        let written = |reach: Visibility| {
            [root, subtree].map(|tree| Change::ReachWritten { tree, reach }).to_vec()
        };

        let shown = roadmaps(public, public, public);
        let hidden = roadmaps(private, private, private);
        let hidden_but_shared = roadmaps(public, private, private);

        let closing = roadmaps(public, private, public);
        let closing = Reach::new(&branches, &closing, &closed).settle(&shown);
        let shared_again = Reach::new(&branches, &hidden_but_shared, &closed).settle(&hidden);
        let not_hidden_yet = Reach::new(&branches, &shown, &closed).settle(&shown);
        let opened_by_mistake = roadmaps(public, public, private);
        let opened_by_mistake =
            Reach::new(&branches, &opened_by_mistake, &closed).settle(&hidden_but_shared);
        let opening = roadmaps(public, public, private);
        let opening = Reach::new(&branches, &opening, &open).settle(&hidden_but_shared);

        assert_eq!(closing.changes(), &written(private)[1..]);
        assert_eq!(shared_again.changes(), []);
        assert_eq!(not_hidden_yet.changes(), written(private));
        assert_eq!(opened_by_mistake.changes(), &written(private)[..1]);
        assert_eq!(opening.changes(), &written(public)[1..]);
    }

    #[test]
    fn a_holder_settles_before_its_subtrees_whatever_their_ids() {
        let root = TreeId::new("t_0000000000000005").unwrap();
        let middle = TreeId::new("t_0000000000000009").unwrap();
        let deepest = TreeId::new("t_0000000000000002").unwrap();
        let trees = [
            Tree::new(root, None),
            Tree::new(
                middle,
                Some(Parent::new(root, StepId::new("Big task").unwrap())),
            ),
            Tree::new(
                deepest,
                Some(Parent::new(middle, StepId::new("Small task").unwrap())),
            ),
        ];
        let branches = Branches::new(trees.iter().collect());

        let roadmaps = |root_meta: Meta| {
            vec![
                roadmap(root, root_meta, &[("Big task", true)]),
                roadmap(middle, Meta::new(String::new()), &[("Small task", true)]),
                roadmap(deepest, Meta::new(String::new()), &[]),
            ]
        };
        let stored = roadmaps(Meta::new("Original".to_owned()));
        let after = roadmaps(Meta::new("Original".to_owned()).with_visibility(Visibility::Public));

        let changes = Reach::new(&branches, &after, &ClosedRoots::default()).settle(&stored);

        assert_eq!(
            changes.changes(),
            [
                Change::ReachWritten {
                    tree: root,
                    reach: Visibility::Public,
                },
                Change::ReachWritten {
                    tree: middle,
                    reach: Visibility::Public,
                },
                Change::ReachWritten {
                    tree: deepest,
                    reach: Visibility::Public,
                },
            ]
        );
    }

    #[test]
    fn a_steps_death_takes_its_branch_private_and_its_revival_brings_the_holders_reach_back() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let below = TreeId::new("t_0000000000000003").unwrap();
        let trees = [
            Tree::new(root, None),
            Tree::new(
                subtree,
                Some(Parent::new(root, StepId::new("Big task").unwrap())),
            ),
            Tree::new(
                below,
                Some(Parent::new(subtree, StepId::new("Small task").unwrap())),
            ),
        ];
        let branches = Branches::new(trees.iter().collect());

        let roadmaps = |owning_step_present: bool, branch_reach: Visibility| {
            let public = Meta::new("Original".to_owned())
                .with_visibility(Visibility::Public)
                .with_reach(Visibility::Public);
            let branch_meta = Meta::new(String::new()).with_reach(branch_reach);
            vec![
                roadmap(root, public, &[("Big task", owning_step_present)]),
                roadmap(subtree, branch_meta.clone(), &[("Small task", true)]),
                roadmap(below, branch_meta, &[]),
            ]
        };

        let standing = roadmaps(true, Visibility::Public);
        let deleted = roadmaps(false, Visibility::Public);
        let death = Reach::new(&branches, &deleted, &ClosedRoots::default()).settle(&standing);

        let hidden = roadmaps(false, Visibility::Private);
        let revived = roadmaps(true, Visibility::Private);
        let revival = Reach::new(&branches, &revived, &ClosedRoots::default()).settle(&hidden);

        assert_eq!(
            death.changes(),
            [
                Change::ReachWritten {
                    tree: subtree,
                    reach: Visibility::Private,
                },
                Change::ReachWritten {
                    tree: below,
                    reach: Visibility::Private,
                },
            ]
        );
        assert_eq!(
            revival.changes(),
            [
                Change::ReachWritten {
                    tree: subtree,
                    reach: Visibility::Public,
                },
                Change::ReachWritten {
                    tree: below,
                    reach: Visibility::Public,
                },
            ]
        );
    }

    #[test]
    fn a_stale_write_to_a_deleted_step_revives_it_and_brings_its_subtrees_reach_back() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let big_task = StepId::new("Big task").unwrap();
        let trees = [
            Tree::new(root, None),
            Tree::new(subtree, Some(Parent::new(root, big_task.clone()))),
        ];
        let branches = Branches::new(trees.iter().collect());

        let roadmaps = || {
            let public = Meta::new("Original".to_owned())
                .with_visibility(Visibility::Public)
                .with_reach(Visibility::Public);
            let hidden = Meta::new(String::new()).with_reach(Visibility::Private);
            vec![
                roadmap(root, public, &[("Big task", false)]),
                roadmap(subtree, hidden, &[("Small task", true)]),
            ]
        };
        let stored = roadmaps();
        let joined = roadmaps();

        let revived = revive(&joined[0], &[Revived::Step(big_task.clone())]);
        let after: Vec<Roadmap> =
            joined.into_iter().map(|roadmap| roadmap.with_changes(&revived)).collect();
        let reach = Reach::new(&branches, &after, &ClosedRoots::default()).settle(&stored);

        assert_eq!(
            revived.merge(reach).changes(),
            [
                Change::StepRevived {
                    tree: root,
                    step: big_task,
                },
                Change::ReachWritten {
                    tree: subtree,
                    reach: Visibility::Public,
                },
            ]
        );
    }

    #[test]
    fn a_branch_reaches_as_far_as_its_holder_whatever_a_commit_flips() {
        #[derive(Clone, Debug, PartialEq)]
        struct Planted {
            holder: usize,
            step: usize,
            stored_public: bool,
            republished: bool,
            stored_closed: bool,
            closing_moved: bool,
            stored_steps: [bool; 3],
            flipped_steps: [bool; 3],
        }

        let tree_count = 12;
        let planted = (
            0..tree_count,
            0..3usize,
            prop::array::uniform4(any::<bool>()),
            prop::array::uniform3(any::<bool>()),
            prop::array::uniform3(any::<bool>()),
        )
            .prop_map(|(holder, step, opening, stored_steps, flipped_steps)| {
                let [stored_public, republished, stored_closed, closing_moved] = opening;
                Planted {
                    holder,
                    step,
                    stored_public,
                    republished,
                    stored_closed,
                    closing_moved,
                    stored_steps,
                    flipped_steps,
                }
            });
        let forests = prop::collection::vec(planted, 1..tree_count).prop_flat_map(|forest| {
            let numbers: Vec<u64> = (1..=forest.len() as u64).collect();
            (Just(forest), Just(numbers).prop_shuffle())
        });
        let mut runner = TestRunner::deterministic();

        let outcome = runner.run(&forests, |(forest, numbers)| {
            let ids: Vec<TreeId> = numbers
                .iter()
                .map(|number| TreeId::new(&format!("t_{number:016x}")).unwrap())
                .collect();
            let step_ids: Vec<StepId> =
                ["Step 0", "Step 1", "Step 2"].map(|id| StepId::new(id).unwrap()).to_vec();
            let holders: Vec<Option<(usize, usize)>> = forest
                .iter()
                .enumerate()
                .map(|(index, planted)| {
                    (planted.holder < index).then_some((planted.holder, planted.step))
                })
                .collect();

            let stored_public: Vec<bool> =
                forest.iter().map(|planted| planted.stored_public).collect();
            let after_public: Vec<bool> = forest
                .iter()
                .zip(&holders)
                .map(|(planted, holder)| {
                    planted.stored_public != (planted.republished && holder.is_none())
                })
                .collect();
            let stored_closed: Vec<bool> =
                forest.iter().map(|planted| planted.stored_closed).collect();
            let after_closed: Vec<bool> = forest
                .iter()
                .map(|planted| planted.stored_closed != planted.closing_moved)
                .collect();
            let stored_steps: Vec<[bool; 3]> =
                forest.iter().map(|planted| planted.stored_steps).collect();
            let after_steps: Vec<[bool; 3]> = forest
                .iter()
                .map(|planted| {
                    [0, 1, 2].map(|step| planted.stored_steps[step] != planted.flipped_steps[step])
                })
                .collect();

            let consistent = |public: &[bool], closed: &[bool], steps: &[[bool; 3]]| {
                let mut reaches: Vec<Visibility> = Vec::new();
                for (index, holder) in holders.iter().enumerate() {
                    let reach = match holder {
                        None if public[index] && !closed[index] => Visibility::Public,
                        None => Visibility::Private,
                        Some((holder, step)) if steps[*holder][*step] => reaches[*holder],
                        Some(_) => Visibility::Private,
                    };
                    reaches.push(reach);
                }
                reaches
            };
            let stored_reaches = consistent(&stored_public, &stored_closed, &stored_steps);

            // What a closing or its end writes on its root, before anything under it follows.
            let after_reaches = consistent(&after_public, &after_closed, &after_steps);
            let written_reaches: Vec<Visibility> = (0..forest.len())
                .map(
                    |index| match forest[index].closing_moved && holders[index].is_none() {
                        true => after_reaches[index],
                        false => stored_reaches[index],
                    },
                )
                .collect();
            let closed: Vec<ClosedRoadmap> = ids
                .iter()
                .zip(&after_closed)
                .filter(|(_, closed)| **closed)
                .map(|(&id, _)| {
                    ClosedRoadmap::new(id, AccountId::new("John Doe"), EpochMillis::new(1_000))
                })
                .collect();

            let trees: Vec<Tree> = ids
                .iter()
                .zip(&holders)
                .map(|(&id, holder)| {
                    let place = holder
                        .map(|(holder, step)| Parent::new(ids[holder], step_ids[step].clone()));
                    Tree::new(id, place)
                })
                .collect();
            let branches = Branches::new(trees.iter().collect());

            let roadmaps = |public: &[bool], reaches: &[Visibility], steps: &[[bool; 3]]| {
                ids.iter()
                    .enumerate()
                    .map(|(index, &id)| {
                        let visibility = match public[index] {
                            true => Visibility::Public,
                            false => Visibility::Private,
                        };
                        let meta = Meta::new(format!("Tree {index}"))
                            .with_visibility(visibility)
                            .with_reach(reaches[index]);
                        let presence: Vec<(&str, bool)> = step_ids
                            .iter()
                            .zip(steps[index])
                            .map(|(step, present)| (step.as_str(), present))
                            .collect();
                        roadmap(id, meta, &presence)
                    })
                    .collect::<Vec<Roadmap>>()
            };
            let stored = roadmaps(&stored_public, &stored_reaches, &stored_steps);
            let after = roadmaps(&after_public, &written_reaches, &after_steps);

            let changes = Reach::new(&branches, &after, &ClosedRoots::new(&closed)).settle(&stored);

            let mut settled: BTreeMap<TreeId, Visibility> =
                ids.iter().copied().zip(written_reaches.iter().copied()).collect();
            for change in changes.changes() {
                let Change::ReachWritten { tree, reach } = change else {
                    unreachable!("reach writes only reach, and wrote {change:?}");
                };
                settled.insert(*tree, *reach);
            }
            let expected: BTreeMap<TreeId, Visibility> =
                ids.iter().copied().zip(after_reaches).collect();
            prop_assert_eq!(settled, expected);

            Ok(())
        });

        assert_eq!(outcome, Ok(()));
    }
}
