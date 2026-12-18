use std::collections::BTreeMap;

use crate::branches::Branches;
use crate::changes::Changes;
use crate::coach::Coach;
use crate::errors::Refusal;
use crate::ids::{AccountId, MessageId, TreeId};
use crate::intent::{MessageRegister, Origin, OverlayRecord, Writes};
use crate::records::Tree;
use crate::roadmap::Roadmap;
use crate::rules::coach::CoachEnding;
use crate::rules::reach::Reach;
use crate::rules::roadmap_death::RoadmapDeath;
use crate::rules::writes::{
    own_guide, refuse_deletion, refuse_final_turn, refuse_folder, refuse_reader_write,
    refuse_visibility, revive,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seat {
    Account,
    Roadmap(TreeId),
    Overlay { tree: TreeId, owner: AccountId },
}

pub struct Held {
    trees: Vec<Tree>,
    roadmaps: Vec<Roadmap>,
    coach: Coach,
}

impl Held {
    pub fn new(trees: Vec<Tree>, roadmaps: Vec<Roadmap>, coach: Coach) -> Held {
        Held {
            trees,
            roadmaps,
            coach,
        }
    }

    pub fn trees(&self) -> &[Tree] {
        &self.trees
    }

    pub fn tree(&self, id: TreeId) -> Option<&Tree> {
        self.trees.iter().find(|tree| tree.id() == id)
    }

    pub fn roadmaps(&self) -> &[Roadmap] {
        &self.roadmaps
    }

    pub fn roadmap(&self, id: TreeId) -> Option<&Roadmap> {
        self.roadmaps.iter().find(|roadmap| roadmap.tree() == id)
    }

    pub fn coach(&self) -> &Coach {
        &self.coach
    }

    pub fn into_roadmaps(self) -> Vec<Roadmap> {
        self.roadmaps
    }

    pub fn branches(&self) -> Branches {
        Branches::new(self.trees.iter().collect())
    }
}

// A record the intent joined that a rule may refuse, in the order the intent joined it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Joined {
    Tree(TreeId),
    Meta(TreeId),
    Overlay(OverlayRecord),
    Message(MessageId),
}

#[derive(Debug, Default)]
pub struct Written {
    writes: Writes,
    joined: Vec<Joined>,
    messages: BTreeMap<MessageId, Vec<MessageRegister>>,
}

impl Written {
    pub fn new(
        writes: Writes,
        joined: Vec<Joined>,
        messages: BTreeMap<MessageId, Vec<MessageRegister>>,
    ) -> Written {
        Written {
            writes,
            joined,
            messages,
        }
    }

    pub fn writes(&self) -> &Writes {
        &self.writes
    }

    pub fn joined(&self) -> &[Joined] {
        &self.joined
    }

    pub fn messages(&self) -> &BTreeMap<MessageId, Vec<MessageRegister>> {
        &self.messages
    }
}

pub struct Consequences<'a> {
    origin: Origin,
    writer: &'a AccountId,
    seat: &'a Seat,
    stored: &'a Held,
    joined: Held,
    written: &'a Written,
}

impl<'a> Consequences<'a> {
    pub fn new(
        origin: Origin,
        writer: &'a AccountId,
        seat: &'a Seat,
        stored: &'a Held,
        joined: Held,
        written: &'a Written,
    ) -> Consequences<'a> {
        Consequences {
            origin,
            writer,
            seat,
            stored,
            joined,
            written,
        }
    }

    pub fn settle(self) -> Result<Changes, Refusal> {
        let branches = self.joined.branches();
        self.refuse(&branches)?;

        let typed = self.owned_guides().merge(self.ended_conversations());
        let revived = self.revivals();
        let ended = self.deaths(&branches);
        let consequences = typed.merge(revived).merge(ended);

        let reached = self.reach(&branches, &consequences);
        Ok(consequences.merge(reached))
    }

    // One rule a joined record, in the order the intent joined them: the first refusal stands.
    pub fn refuse(&self, branches: &Branches) -> Result<(), Refusal> {
        for joined in self.written.joined() {
            match (joined, self.seat) {
                (Joined::Tree(id), Seat::Account) => {
                    let trees = self.written.writes().account().trees().writes();
                    let Some(write) = trees.into_iter().find(|write| write.record().id() == *id)
                    else {
                        continue;
                    };
                    let stored = self.stored.tree(*id);
                    // A tree dead before the write and after it holds nothing a rule reads (G1).
                    let Some(after) = self.joined.tree(*id) else {
                        continue;
                    };
                    refuse_deletion(branches, self.origin, stored, after, write)?;
                    refuse_folder(branches, stored, after, write)?;
                }
                (Joined::Meta(tree), Seat::Roadmap(seat)) if tree == seat => {
                    let roadmap = self.written.writes().roadmap(*tree);
                    let Some(meta) = roadmap.and_then(|written| written.meta()) else {
                        continue;
                    };
                    refuse_visibility(branches, *tree, meta)?;
                }
                (Joined::Overlay(record), Seat::Overlay { tree, owner }) => {
                    refuse_reader_write(*tree, owner, self.writer, *record)?;
                }
                (Joined::Message(message), Seat::Account) => {
                    let Some(registers) = self.written.messages().get(message) else {
                        continue;
                    };
                    let stored = self.stored.coach().message(message);
                    let Some(after) = self.joined.coach().message(message) else {
                        continue;
                    };
                    refuse_final_turn(stored, after, registers)?;
                }
                (Joined::Tree(_), Seat::Roadmap(_) | Seat::Overlay { .. })
                | (Joined::Meta(_), Seat::Account | Seat::Roadmap(_) | Seat::Overlay { .. })
                | (Joined::Overlay(_), Seat::Account | Seat::Roadmap(_))
                | (Joined::Message(_), Seat::Roadmap(_) | Seat::Overlay { .. }) => {}
            }
        }

        Ok(())
    }

    pub fn owned_guides(&self) -> Changes {
        let Seat::Roadmap(tree) = self.seat else {
            return Changes::default();
        };
        let roadmap = self.written.writes().roadmap(*tree);
        let Some(written) = roadmap.and_then(|written| written.meta()) else {
            return Changes::default();
        };
        let after = self.joined.roadmap(*tree).and_then(Roadmap::meta);
        let Some(after) = after else {
            return Changes::default();
        };

        let stored = self.stored.roadmap(*tree).and_then(Roadmap::meta);
        own_guide(*tree, stored, after, written)
    }

    pub fn ended_conversations(&self) -> Changes {
        CoachEnding::new(self.joined.coach()).settle(self.stored.coach())
    }

    pub fn revivals(&self) -> Changes {
        let Seat::Roadmap(tree) = self.seat else {
            return Changes::default();
        };
        let Some(written) = self.written.writes().roadmap(*tree) else {
            return Changes::default();
        };
        let Some(after) = self.joined.roadmap(*tree) else {
            return Changes::default();
        };

        revive(after, written)
    }

    pub fn deaths(&self, branches: &Branches) -> Changes {
        match self.seat {
            Seat::Account => {
                let roadmaps = self.joined.roadmaps().iter().collect();
                RoadmapDeath::new(branches, roadmaps).end(self.stored.trees(), self.joined.coach())
            }
            Seat::Roadmap(_) | Seat::Overlay { .. } => Changes::default(),
        }
    }

    pub fn reach(self, branches: &Branches, consequences: &Changes) -> Changes {
        let roadmaps: Vec<Roadmap> = self
            .joined
            .into_roadmaps()
            .into_iter()
            .map(|roadmap| roadmap.with_changes(consequences))
            .collect();

        Reach::new(branches, &roadmaps).settle(self.stored.roadmaps())
    }
}

#[cfg(test)]
mod tests {
    use crate::changes::Change;
    use crate::coach::{CoachMessage, CoachThread, MessageState};
    use crate::ids::{FracKey, StepId, ThreadId};
    use crate::intent::{
        AccountWrites, OverlayWrites, RoadmapWrites, StepRegister, TreeRegister, Write,
    };
    use crate::records::{Meta, Parent, Step, Visibility};
    use crate::time::RecordStamp;

    use super::*;

    #[test]
    fn a_replicas_delete_of_a_subtree_is_refused_and_the_servers_ends_the_subtrees_under_it() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let below = TreeId::new("t_0000000000000003").unwrap();
        let owner = AccountId::new("John Doe");
        let step = |id: &str| StepId::new(id).unwrap();
        let trees = |subtree_present: bool| {
            vec![
                Tree::new(root, None),
                Tree::new(subtree, Some(Parent::new(root, step("Big task"))))
                    .with_present(subtree_present),
                Tree::new(below, Some(Parent::new(subtree, step("Small task")))),
            ]
        };
        let no_coach = || Coach::new(vec![], vec![], vec![], vec![]).unwrap();
        let stored = Held::new(trees(true), vec![], no_coach());
        let joined = || Held::new(trees(false), vec![], no_coach());

        let mut account = AccountWrites::default();
        let death = Tree::new(subtree, None).with_present(false);
        account.add_tree(Write::new(death, &[TreeRegister::Life]));
        let written = Written::new(
            Writes::default().with_account(account),
            vec![Joined::Tree(subtree)],
            BTreeMap::new(),
        );

        let seat = Seat::Account;
        let by_replica =
            Consequences::new(Origin::Replica, &owner, &seat, &stored, joined(), &written).settle();
        let by_server =
            Consequences::new(Origin::Server, &owner, &seat, &stored, joined(), &written).settle();

        assert_eq!(
            by_replica.map_err(|refusal| refusal.code()),
            Err("not-a-root")
        );
        assert_eq!(
            by_server.map(|changes| changes.changes().to_vec()),
            Ok(vec![Change::RoadmapEnded { tree: below }])
        );
    }

    #[test]
    fn the_first_joined_record_a_rule_refuses_names_the_refusal() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let owner = AccountId::new("John Doe");
        let place = Parent::new(root, StepId::new("Big task").unwrap());
        let thread = ThreadId::new("thread-0001").unwrap();
        let message = MessageId::new("message-0001").unwrap();

        let trees = |present: bool| {
            vec![
                Tree::new(root, None),
                Tree::new(subtree, Some(place.clone())).with_present(present),
            ]
        };
        let coach = || {
            Coach::new(
                vec![CoachThread::new(thread.clone(), Some(root))],
                vec![CoachMessage::new(
                    message.clone(),
                    Some(thread.clone()),
                    MessageState::Completed,
                )],
                vec![],
                vec![],
            )
            .unwrap()
        };
        let stored = Held::new(trees(true), vec![], coach());
        let joined = || Held::new(trees(false), vec![], coach());

        let mut account = AccountWrites::default();
        let death = Tree::new(subtree, None).with_present(false);
        account.add_tree(Write::new(death, &[TreeRegister::Life]));
        let messages = BTreeMap::from([(message.clone(), vec![MessageRegister::Text])]);
        let written = |joined: Vec<Joined>| {
            Written::new(
                Writes::default().with_account(account.clone()),
                joined,
                messages.clone(),
            )
        };
        let tree_first = written(vec![
            Joined::Tree(subtree),
            Joined::Message(message.clone()),
        ]);
        let message_first = written(vec![
            Joined::Message(message.clone()),
            Joined::Tree(subtree),
        ]);

        let seat = Seat::Account;
        let origin = Origin::Replica;
        let by_tree_first =
            Consequences::new(origin, &owner, &seat, &stored, joined(), &tree_first).settle();
        let by_message_first =
            Consequences::new(origin, &owner, &seat, &stored, joined(), &message_first).settle();

        assert_eq!(
            by_tree_first.map_err(|refusal| refusal.code()),
            Err("not-a-root")
        );
        assert_eq!(
            by_message_first.map_err(|refusal| refusal.code()),
            Err("turn-final")
        );
    }

    #[test]
    fn a_step_revived_by_a_write_brings_the_reach_of_its_subtree_back() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let owner = AccountId::new("John Doe");
        let holder = StepId::new("Big task").unwrap();
        let trees = vec![
            Tree::new(root, None),
            Tree::new(subtree, Some(Parent::new(root, holder.clone()))),
        ];
        let public = Meta::new("Original entity".to_owned())
            .with_visibility(Visibility::Public)
            .with_reach(Visibility::Public);
        let private_subtree = Meta::new(String::new())
            .with_root(Some(root))
            .with_depth(1)
            .with_reach(Visibility::Private);
        let step = |present: bool| {
            Step::new(holder.clone(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_present(present)
        };
        let held = |present: bool| {
            let root_roadmap = Roadmap::new(
                root,
                Some(public.clone()),
                vec![step(present)],
                vec![],
                vec![],
                vec![],
                vec![],
            );
            let subtree_roadmap = Roadmap::new(
                subtree,
                Some(private_subtree.clone()),
                vec![],
                vec![],
                vec![],
                vec![],
                vec![],
            );
            Held::new(
                trees.clone(),
                vec![root_roadmap.unwrap(), subtree_roadmap.unwrap()],
                Coach::new(vec![], vec![], vec![], vec![]).unwrap(),
            )
        };
        let stored = held(false);
        let joined = held(false);

        let mut written_roadmap = RoadmapWrites::default();
        written_roadmap.add_step(Write::new(
            step(true),
            &[StepRegister::Life, StepRegister::Label],
        ));
        let writes = Writes::new(root, written_roadmap, OverlayWrites::default());
        let written = Written::new(writes, vec![], BTreeMap::new());

        let seat = Seat::Roadmap(root);
        let changes =
            Consequences::new(Origin::Replica, &owner, &seat, &stored, joined, &written).settle();

        assert_eq!(
            changes.map(|changes| changes.changes().to_vec()),
            Ok(vec![
                Change::StepRevived {
                    tree: root,
                    step: holder,
                },
                Change::ReachWritten {
                    tree: subtree,
                    reach: Visibility::Public,
                },
            ])
        );
    }
}
