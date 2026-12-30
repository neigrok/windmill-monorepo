use std::collections::BTreeSet;

use crate::changes::{Change, Changes};
use crate::coach::{Coach, CoachProposal, CoachThread};
use crate::ids::{MessageId, ThreadId, TreeId};
use crate::records::Life;

pub struct CoachEnding<'a> {
    coach: &'a Coach,
}

impl<'a> CoachEnding<'a> {
    pub fn new(coach: &'a Coach) -> CoachEnding<'a> {
        CoachEnding { coach }
    }

    pub fn settle(&self, stored: &Coach) -> Changes {
        let mut changes = Changes::default();

        for thread in stored.threads().into_iter().filter(|thread| thread.present()) {
            let died = self.coach.thread(thread.id()).is_some_and(|after| !after.present());
            if died {
                changes = changes.merge(self.end_conversation(thread.id()));
            }
        }

        for message in stored.messages().into_iter().filter(|message| message.present()) {
            let died = self.coach.message(message.id()).is_some_and(|after| !after.present());
            if died {
                changes = changes.merge(self.end_write_fates(message.id()));
            }
        }

        changes
    }

    pub fn end_about(&self, trees: &BTreeSet<TreeId>) -> Changes {
        let mut standing_threads: Vec<&CoachThread> = trees
            .iter()
            .flat_map(|&tree| self.coach.tree_threads(tree))
            .filter(|thread| thread.present())
            .collect();
        standing_threads.sort_by_key(|thread| thread.id());

        let mut changes = Changes::default();
        for thread in standing_threads {
            changes.add(Change::ThreadEnded {
                thread: thread.id().clone(),
            });
            changes = changes.merge(self.end_conversation(thread.id()));
        }

        let mut standing_proposals: Vec<&CoachProposal> = trees
            .iter()
            .flat_map(|&tree| self.coach.tree_proposals(tree))
            .filter(|proposal| proposal.present())
            .collect();
        standing_proposals.sort_by_key(|proposal| proposal.id());

        for proposal in standing_proposals {
            changes.add(Change::ProposalEnded {
                proposal: proposal.id().clone(),
            });
        }

        changes
    }

    pub fn end_conversation(&self, thread: &ThreadId) -> Changes {
        let mut changes = Changes::default();

        for message in self.coach.thread_messages(thread) {
            if message.present() {
                changes.add(Change::MessageEnded {
                    message: message.id().clone(),
                });
            }
            changes = changes.merge(self.end_write_fates(message.id()));
        }

        for proposal in self.coach.thread_proposals(thread) {
            if proposal.present() {
                changes.add(Change::ProposalEnded {
                    proposal: proposal.id().clone(),
                });
            }
        }

        changes
    }

    pub fn end_write_fates(&self, message: &MessageId) -> Changes {
        let ended_write_fates = self
            .coach
            .message_write_fates(message)
            .into_iter()
            .filter(|write_fate| write_fate.present())
            .map(|write_fate| Change::WriteFateEnded {
                write_fate: write_fate.id().clone(),
            })
            .collect();

        Changes::new(ended_write_fates)
    }
}

#[cfg(test)]
mod tests {
    use crate::coach::{CoachMessage, CoachProposal, CoachWriteFate, MessageState};
    use crate::ids::{ProposalId, WriteFateId};

    use super::*;

    #[test]
    fn a_conversations_death_ends_its_messages_their_write_fates_and_its_proposals_and_no_other_conversation()
     {
        let thread = |id: &str| ThreadId::new(id).unwrap();
        let message = |id: &str| MessageId::new(id).unwrap();
        let fate = |id: &str| WriteFateId::new(id).unwrap();
        let proposal = |id: &str| ProposalId::new(id).unwrap();
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let coach = |ended_present: bool| {
            Coach::new(
                vec![
                    CoachThread::new(thread("ended-thread"), Some(tree))
                        .with_present(ended_present),
                    CoachThread::new(thread("other-thread"), Some(tree)),
                ],
                vec![
                    CoachMessage::new(
                        message("first-message"),
                        Some(thread("ended-thread")),
                        MessageState::Completed,
                    ),
                    CoachMessage::new(
                        message("earlier-message"),
                        Some(thread("ended-thread")),
                        MessageState::Failed,
                    )
                    .with_present(false),
                    CoachMessage::new(
                        message("other-message"),
                        Some(thread("other-thread")),
                        MessageState::Running,
                    ),
                ],
                vec![
                    CoachProposal::new(
                        proposal("ended-proposal"),
                        Some(thread("ended-thread")),
                        Some(tree),
                    ),
                    CoachProposal::new(
                        proposal("other-proposal"),
                        Some(thread("other-thread")),
                        Some(tree),
                    ),
                ],
                vec![
                    CoachWriteFate::new(fate("first-write-fate"), Some(message("first-message"))),
                    CoachWriteFate::new(
                        fate("earlier-write-fate"),
                        Some(message("earlier-message")),
                    ),
                    CoachWriteFate::new(fate("other-write-fate"), Some(message("other-message"))),
                ],
            )
            .unwrap()
        };

        let changes = CoachEnding::new(&coach(false)).settle(&coach(true));

        assert_eq!(
            changes.changes(),
            [
                Change::WriteFateEnded {
                    write_fate: fate("earlier-write-fate"),
                },
                Change::MessageEnded {
                    message: message("first-message"),
                },
                Change::WriteFateEnded {
                    write_fate: fate("first-write-fate"),
                },
                Change::ProposalEnded {
                    proposal: proposal("ended-proposal"),
                },
            ]
        );
    }

    #[test]
    fn a_messages_death_ends_its_write_fates() {
        let thread = ThreadId::new("only-thread").unwrap();
        let message = |id: &str| MessageId::new(id).unwrap();
        let fate = |id: &str| WriteFateId::new(id).unwrap();
        let coach = |ended_present: bool| {
            Coach::new(
                vec![CoachThread::new(thread.clone(), None)],
                vec![
                    CoachMessage::new(
                        message("ended-message"),
                        Some(thread.clone()),
                        MessageState::Completed,
                    )
                    .with_present(ended_present),
                    CoachMessage::new(
                        message("other-message"),
                        Some(thread.clone()),
                        MessageState::Completed,
                    ),
                ],
                vec![],
                vec![
                    CoachWriteFate::new(fate("ended-write-fate"), Some(message("ended-message"))),
                    CoachWriteFate::new(fate("other-write-fate"), Some(message("other-message"))),
                ],
            )
            .unwrap()
        };

        let changes = CoachEnding::new(&coach(false)).settle(&coach(true));

        assert_eq!(
            changes.changes(),
            [Change::WriteFateEnded {
                write_fate: fate("ended-write-fate"),
            }]
        );
    }
}
