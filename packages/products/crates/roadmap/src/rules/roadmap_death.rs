use std::collections::{BTreeMap, BTreeSet};

use crate::branches::Branches;
use crate::changes::{Change, Changes};
use crate::coach::Coach;
use crate::ids::TreeId;
use crate::intent::AccountWrites;
use crate::records::{Life, Parent, Tree};
use crate::roadmap::Roadmap;
use crate::rules::coach::CoachEnding;

pub struct RoadmapDeath<'a> {
    branches: &'a Branches,
    roadmaps: BTreeMap<TreeId, &'a Roadmap>,
}

impl<'a> RoadmapDeath<'a> {
    pub fn new(branches: &'a Branches, roadmaps: Vec<&'a Roadmap>) -> RoadmapDeath<'a> {
        RoadmapDeath {
            branches,
            roadmaps: roadmaps.into_iter().map(|roadmap| (roadmap.tree(), roadmap)).collect(),
        }
    }

    // The trees an intent kills: those its writes kill, and those it joined dead.
    pub fn dying(written: &AccountWrites, joined: &[Tree]) -> Vec<TreeId> {
        let joined_dead = joined.iter().filter(|tree| !tree.present()).map(Tree::id);
        written.dying_trees().into_iter().chain(joined_dead).collect()
    }

    pub fn ended(&self, dying: &[TreeId]) -> BTreeSet<TreeId> {
        dying.iter().flat_map(|&tree| [tree].into_iter().chain(self.branches.under(tree))).collect()
    }

    // The roadmaps that end with these where they stand: each alive one, and every alive subtree under it.
    pub fn lost(&self, dying: &[TreeId]) -> BTreeSet<TreeId> {
        let standing: Vec<TreeId> = dying
            .iter()
            .copied()
            .filter(|&tree| self.branches.tree(tree).is_some_and(Tree::present))
            .collect();

        self.ended(&standing)
    }

    // The roadmaps that stay through these endings: the alive ones that do not end, whose steps an opener may be.
    pub fn staying(&self, ended: &BTreeSet<TreeId>) -> BTreeSet<TreeId> {
        let trees = self.branches.trees().into_iter();
        trees.filter(|tree| tree.present() && !ended.contains(&tree.id())).map(Tree::id).collect()
    }

    // The steps whose alive pointer, in a roadmap that stays, opens one that ends, whatever the steps hold.
    pub fn pointing(&self, ended: &BTreeSet<TreeId>) -> BTreeSet<Parent> {
        let staying = self.staying(ended);
        self.roadmaps
            .values()
            .filter(|roadmap| staying.contains(&roadmap.tree()))
            .flat_map(|roadmap| {
                roadmap
                    .pointers()
                    .into_iter()
                    .filter(|pointer| pointer.present() && ended.contains(&pointer.opens()))
                    .map(|pointer| Parent::new(roadmap.tree(), pointer.step().clone()))
            })
            .collect()
    }

    // Of the steps `pointing` names, the alive ones that own no subtree, or whose subtree the undo uproots.
    pub fn openers(&self, ended: &BTreeSet<TreeId>, uprooted: Option<&Parent>) -> Vec<Parent> {
        let pointing = self.pointing(ended);
        self.openers_among(&pointing, uprooted)
    }

    // Of these pointing steps, the alive ones here that own no subtree, or whose subtree the undo uproots.
    pub fn openers_among(
        &self,
        pointing: &BTreeSet<Parent>,
        uprooted: Option<&Parent>,
    ) -> Vec<Parent> {
        self.roadmaps
            .values()
            .flat_map(|roadmap| {
                roadmap.steps().iter().filter(|step| step.present()).map(|step| {
                    (
                        Parent::new(roadmap.tree(), step.id().clone()),
                        step.branch(),
                    )
                })
            })
            .filter(|(place, _)| pointing.contains(place))
            .filter(|(place, branch)| branch.is_none() || uprooted == Some(place))
            .map(|(place, _)| place)
            .collect()
    }

    pub fn end(&self, stored: &[Tree], coach: &Coach) -> Changes {
        let died: Vec<TreeId> = stored
            .iter()
            .filter(|tree| tree.present())
            .filter(|tree| self.branches.tree(tree.id()).is_some_and(|after| !after.present()))
            .map(Tree::id)
            .collect();
        let ended = self.ended(&died);

        let ended_subtrees = died
            .iter()
            .flat_map(|&tree| self.branches.under(tree))
            .map(|tree| Change::RoadmapEnded { tree })
            .collect();

        let ended_conversations = CoachEnding::new(coach).end_about(&ended);

        let ended_openers = self
            .openers(&ended, None)
            .into_iter()
            .map(|place| Change::StepEnded {
                tree: place.tree(),
                step: place.step().clone(),
            })
            .collect();

        Changes::new(ended_subtrees).merge(ended_conversations).merge(Changes::new(ended_openers))
    }
}

#[cfg(test)]
mod tests {
    use crate::coach::{CoachMessage, CoachProposal, CoachThread, CoachWriteFate, MessageState};
    use crate::ids::{FracKey, MessageId, ProposalId, StepId, ThreadId, WriteFateId};
    use crate::intent::{TreeRegister, Write};
    use crate::records::{Branch, Meta, Pointer, Step};
    use crate::time::RecordStamp;

    use super::*;

    #[test]
    fn an_intent_kills_the_trees_its_writes_kill_and_those_it_joined_dead() {
        let killed = TreeId::new("t_0000000000000001").unwrap();
        let renamed = TreeId::new("t_0000000000000002").unwrap();
        let joined_dead = TreeId::new("t_0000000000000003").unwrap();
        let joined_alive = TreeId::new("t_0000000000000004").unwrap();
        let mut written = AccountWrites::default();
        written.add_tree(Write::new(
            Tree::new(killed, None).with_present(false),
            &[TreeRegister::Life],
        ));
        written.add_tree(Write::new(
            Tree::new(renamed, None).with_present(false),
            &[TreeRegister::Folder],
        ));
        let joined = [
            Tree::new(joined_dead, None).with_present(false),
            Tree::new(joined_alive, None),
        ];

        let dying = RoadmapDeath::dying(&written, &joined);

        assert_eq!(dying, [killed, joined_dead]);
    }

    #[test]
    fn a_roots_death_ends_its_subtrees_the_conversations_about_them_and_the_steps_opening_them() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let below = TreeId::new("t_0000000000000003").unwrap();
        let other_root = TreeId::new("t_0000000000000004").unwrap();
        let other_subtree = TreeId::new("t_0000000000000005").unwrap();
        let dead_root = TreeId::new("t_0000000000000006").unwrap();
        let step = |id: &str| StepId::new(id).unwrap();
        let trees = |root_present: bool| {
            vec![
                Tree::new(root, None).with_present(root_present),
                Tree::new(subtree, Some(Parent::new(root, step("Big task")))),
                Tree::new(below, Some(Parent::new(subtree, step("Small task")))),
                Tree::new(other_root, None),
                Tree::new(other_subtree, Some(Parent::new(other_root, step("Owner")))),
                Tree::new(dead_root, None).with_present(false),
            ]
        };

        let roadmaps = || -> Vec<Roadmap> {
            let owning = Step::new(step("Big task"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped)));
            let holder = Roadmap::new(
                root,
                Some(Meta::new("Original".to_owned())),
                vec![owning],
                vec![],
                vec![],
                vec![],
                vec![],
            )
            .unwrap();
            let opener =
                Step::new(step("Opener"), RecordStamp::Unstamped).with_ord(FracKey::new("a0"));
            let owner = Step::new(step("Owner"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a1"))
                .with_branch(Some(Branch::new(other_subtree, RecordStamp::Unstamped)));
            let gone = Step::new(step("Gone opener"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a2"))
                .with_present(false);
            let pointers = vec![
                Pointer::new(step("Opener"), subtree, RecordStamp::Unstamped),
                Pointer::new(step("Owner"), root, RecordStamp::Unstamped),
                Pointer::new(step("Gone opener"), root, RecordStamp::Unstamped),
            ];
            let other = Roadmap::new(
                other_root,
                Some(Meta::new("Other".to_owned())),
                vec![opener, owner, gone],
                vec![],
                vec![],
                vec![],
                pointers,
            )
            .unwrap();
            let stale = Roadmap::new(
                dead_root,
                Some(Meta::new("Dead".to_owned())),
                vec![
                    Step::new(step("Stale opener"), RecordStamp::Unstamped)
                        .with_ord(FracKey::new("a0")),
                ],
                vec![],
                vec![],
                vec![],
                vec![Pointer::new(
                    step("Stale opener"),
                    subtree,
                    RecordStamp::Unstamped,
                )],
            )
            .unwrap();
            vec![holder, other, stale]
        };

        let thread = |id: &str| ThreadId::new(id).unwrap();
        let message = |id: &str| MessageId::new(id).unwrap();
        let coach = || {
            Coach::new(
                vec![
                    CoachThread::new(thread("about-big-task"), Some(subtree)),
                    CoachThread::new(thread("about-everything"), None),
                    CoachThread::new(thread("about-other-root"), Some(other_root)),
                ],
                vec![
                    CoachMessage::new(
                        message("first-message"),
                        Some(thread("about-big-task")),
                        MessageState::Completed,
                    ),
                    CoachMessage::new(
                        message("other-message"),
                        Some(thread("about-everything")),
                        MessageState::Completed,
                    ),
                ],
                vec![
                    CoachProposal::new(
                        ProposalId::new("first-proposal").unwrap(),
                        Some(thread("about-big-task")),
                        Some(subtree),
                    ),
                    CoachProposal::new(
                        ProposalId::new("second-proposal").unwrap(),
                        Some(thread("about-everything")),
                        Some(root),
                    ),
                    CoachProposal::new(
                        ProposalId::new("other-proposal").unwrap(),
                        Some(thread("about-everything")),
                        Some(other_root),
                    ),
                ],
                vec![CoachWriteFate::new(
                    WriteFateId::new("first-write-fate").unwrap(),
                    Some(message("first-message")),
                )],
            )
            .unwrap()
        };

        let stored = trees(true);
        let after = trees(false);
        let branches = Branches::new(after.iter().collect());
        let roadmaps = roadmaps();

        let changes =
            RoadmapDeath::new(&branches, roadmaps.iter().collect()).end(&stored, &coach());

        assert_eq!(
            changes.changes(),
            [
                Change::RoadmapEnded { tree: subtree },
                Change::RoadmapEnded { tree: below },
                Change::ThreadEnded {
                    thread: thread("about-big-task"),
                },
                Change::MessageEnded {
                    message: message("first-message"),
                },
                Change::WriteFateEnded {
                    write_fate: WriteFateId::new("first-write-fate").unwrap(),
                },
                Change::ProposalEnded {
                    proposal: ProposalId::new("first-proposal").unwrap(),
                },
                Change::ProposalEnded {
                    proposal: ProposalId::new("second-proposal").unwrap(),
                },
                Change::StepEnded {
                    tree: other_root,
                    step: step("Opener"),
                },
            ]
        );
    }

    #[test]
    fn an_uprooted_step_reads_as_owning_no_subtree_so_its_pointer_opens_what_the_undo_ends() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let owning = Parent::new(root, StepId::new("Big task").unwrap());
        let trees = [
            Tree::new(root, None),
            Tree::new(subtree, Some(owning.clone())),
        ];
        let branches = Branches::new(trees.iter().collect());

        let step = Step::new(owning.step().clone(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped)));
        let pointer = Pointer::new(owning.step().clone(), subtree, RecordStamp::Unstamped);
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmaps = [Roadmap::new(
            root,
            meta,
            vec![step],
            vec![],
            vec![],
            vec![],
            vec![pointer],
        )
        .unwrap()];
        let death = RoadmapDeath::new(&branches, roadmaps.iter().collect());

        let ended = death.ended(&[subtree]);
        let while_it_owns = death.openers(&ended, None);
        let once_uprooted = death.openers(&ended, Some(&owning));

        assert_eq!(ended, BTreeSet::from([subtree]));
        assert_eq!(while_it_owns, []);
        assert_eq!(once_uprooted, [owning]);
    }

    #[test]
    fn discovery_finds_every_alive_pointer_to_a_lost_roadmap_and_the_steps_read_later_keep_the_openers()
     {
        let plan = TreeId::new("t_0000000000000001").unwrap();
        let goal = TreeId::new("t_0000000000000002").unwrap();
        let goal_branch = TreeId::new("t_0000000000000003").unwrap();
        let gone = TreeId::new("t_0000000000000004").unwrap();
        let trees = [
            Tree::new(plan, None),
            Tree::new(goal, None),
            Tree::new(
                goal_branch,
                Some(Parent::new(goal, StepId::new("Big task").unwrap())),
            ),
            Tree::new(gone, None).with_present(false),
        ];
        let branches = Branches::new(trees.iter().collect());

        let opening = Parent::new(plan, StepId::new("Open goal").unwrap());
        let deleted = Parent::new(plan, StepId::new("Deleted step").unwrap());
        let owning = Parent::new(plan, StepId::new("Owning step").unwrap());
        let unpointed = Parent::new(plan, StepId::new("Dropped pointer").unwrap());
        let pointers = vec![
            Pointer::new(opening.step().clone(), goal, RecordStamp::Unstamped),
            Pointer::new(deleted.step().clone(), goal_branch, RecordStamp::Unstamped),
            Pointer::new(owning.step().clone(), goal, RecordStamp::Unstamped),
            Pointer::new(unpointed.step().clone(), goal, RecordStamp::Unstamped)
                .with_present(false),
        ];
        let discovered =
            [Roadmap::new(plan, None, vec![], vec![], vec![], vec![], pointers).unwrap()];

        let steps = vec![
            Step::new(opening.step().clone(), RecordStamp::Unstamped).with_ord(FracKey::new("a0")),
            Step::new(deleted.step().clone(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a1"))
                .with_present(false),
            Step::new(owning.step().clone(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a2"))
                .with_branch(Some(Branch::new(goal_branch, RecordStamp::Unstamped))),
        ];
        let stepped = [Roadmap::new(plan, None, steps, vec![], vec![], vec![], vec![]).unwrap()];

        let lost = RoadmapDeath::new(&branches, Vec::new()).lost(&[goal, gone]);
        let pointing = RoadmapDeath::new(&branches, discovered.iter().collect()).pointing(&lost);
        let openers =
            RoadmapDeath::new(&branches, stepped.iter().collect()).openers_among(&pointing, None);

        assert_eq!(lost, BTreeSet::from([goal, goal_branch]));
        assert_eq!(pointing, BTreeSet::from([opening.clone(), deleted, owning]));
        assert_eq!(openers, [opening]);
    }
}
