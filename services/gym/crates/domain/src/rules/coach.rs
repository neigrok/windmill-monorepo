use crate::changes::{Change, Changes};
use crate::coach::{Message, MessageRegister, Role};
use crate::errors::Refusal;
use crate::proposal::{RoutineProposal, WorkoutProposal};

// A conversation takes its messages with it; what it proposed outlives it, no longer pointing at it.
pub fn end_thread(
    messages: &[&Message],
    routine_proposals: &[&RoutineProposal],
    workout_proposals: &[&WorkoutProposal],
) -> Changes {
    let messages_ended = messages.iter().map(|message| Change::MessageEnded(message.id().clone()));
    let routine_proposals_unthreaded = routine_proposals
        .iter()
        .map(|proposal| Change::RoutineProposalUnthreaded(proposal.id().clone()));
    let workout_proposals_unthreaded = workout_proposals
        .iter()
        .map(|proposal| Change::WorkoutProposalUnthreaded(proposal.id().clone()));

    Changes::new(
        messages_ended
            .chain(routine_proposals_unthreaded)
            .chain(workout_proposals_unthreaded)
            .collect(),
    )
}

// `sent` are the registers the intent sends otherwise than they stood, whether or not its write won the join.
pub fn write_message(
    stored: Option<&Message>,
    joined: &Message,
    sent: &[MessageRegister],
) -> Result<(), Refusal> {
    match joined.role() {
        Role::Lifter => {
            if let Some(register) = sent.iter().find(|register| register.is_coach_s()) {
                return Err(Refusal::LifterRegister(register.name()));
            }
            if joined.text().len() > Message::MAX_QUESTION_BYTES {
                return Err(Refusal::QuestionLength {
                    bytes: joined.text().len(),
                });
            }
        }
        Role::Coach => {
            if stored.is_none() && joined.replica().is_none() {
                return Err(Refusal::AnswerUnsigned(joined.id().clone()));
            }
        }
    }

    for register in sent {
        register.refuse_off_shape().map_err(Refusal::MessageShape)?;
    }

    let Some(ended) = stored.filter(|stored| stored.state().is_final()) else {
        return Ok(());
    };
    match sent.iter().find(|register| register.is_final_with_the_turn()) {
        Some(register) => Err(Refusal::MessageFinal {
            state: ended.state(),
            register: register.name(),
        }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coach::{Held, MessageState};
    use crate::errors::ShapeError;
    use crate::ids::{
        MessageId, RoutineId, RoutineProposalId, ThreadId, WorkoutId, WorkoutProposalId,
    };
    use crate::proposal::{Diff, Door, Proposal, ProposalSource, RoutineIntent};
    use crate::time::EpochMillis;
    use crate::values::Name;

    fn message(role: Role) -> Message {
        Message::new(
            MessageId::new("message-1").unwrap(),
            ThreadId::new("thread-01").unwrap(),
            role,
            EpochMillis::new(1_800_000_000_000),
        )
    }

    #[test]
    fn a_conversation_s_end_takes_its_messages_and_frees_what_it_proposed() {
        let source = ProposalSource::new(
            Door::Ask,
            None,
            None,
            Some(ThreadId::new("thread-01").unwrap()),
        );
        let for_routine = RoutineProposal::new(
            RoutineId::new("routine-1").unwrap(),
            RoutineIntent::Remove,
            Name::new("Leg day"),
            Proposal::new(
                RoutineProposalId::new("proposal-1").unwrap(),
                Diff::new(&[], &[]),
                source.clone(),
            ),
        );
        let for_workout = WorkoutProposal::new(
            WorkoutId::new("workout-1").unwrap(),
            Proposal::new(
                WorkoutProposalId::new("proposal-2").unwrap(),
                Diff::new(&[], &[]),
                source,
            ),
        );

        assert_eq!(
            end_thread(&[&message(Role::Lifter)], &[&for_routine], &[&for_workout]),
            Changes::new(vec![
                Change::MessageEnded(MessageId::new("message-1").unwrap()),
                Change::RoutineProposalUnthreaded(RoutineProposalId::new("proposal-1").unwrap()),
                Change::WorkoutProposalUnthreaded(WorkoutProposalId::new("proposal-2").unwrap()),
            ])
        );
    }

    #[test]
    fn a_lifter_s_message_is_its_text_alone_within_8000_bytes() {
        let longest = message(Role::Lifter).with_text("é".repeat(4_000));
        let longer = message(Role::Lifter).with_text("é".repeat(4_001));
        let text = [MessageRegister::Text];

        assert_eq!(write_message(None, &longest, &text), Ok(()));

        let refusals = [
            write_message(None, &longer, &text).unwrap_err(),
            write_message(
                None,
                &longest,
                &[MessageRegister::Text, MessageRegister::State],
            )
            .unwrap_err(),
        ];
        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            ["invalid", "invalid"]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "a lifter's message holds up to 8000 bytes, and this one is 8002",
                "a lifter's message carries no state",
            ]
        );
    }

    #[test]
    fn an_answer_names_its_writer_and_sends_calls_of_the_shared_shape() {
        let unsigned = message(Role::Coach);
        let signed = message(Role::Coach).with_replica("rp_1".to_owned());
        let calls = MessageRegister::Calls(Held::Shaped(vec![]));
        let off_shape = MessageRegister::Calls(Held::OffShape(ShapeError::Member {
            path: "calls/0/outcome".to_owned(),
        }));

        assert_eq!(write_message(None, &signed, &[calls]), Ok(()));
        assert_eq!(write_message(Some(&unsigned), &unsigned, &[]), Ok(()));

        let refusals = [
            write_message(None, &unsigned, &[]).unwrap_err(),
            write_message(None, &signed, &[off_shape]).unwrap_err(),
        ];
        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            ["invalid", "invalid"]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "answer message-1 names no device that writes it",
                "calls/0/outcome is missing or of another type than its shape gives it",
            ]
        );
    }

    #[test]
    fn a_turn_its_writer_ended_stands_and_one_another_device_gave_up_on_does_not() {
        let answer = message(Role::Coach).with_replica("rp_1".to_owned());
        let completed = answer.clone().with_state(MessageState::Completed);
        let interrupted = answer.with_state(MessageState::Interrupted);

        assert_eq!(
            write_message(Some(&interrupted), &completed, &[MessageRegister::Text]),
            Ok(())
        );
        assert_eq!(
            write_message(Some(&completed), &completed, &[MessageRegister::Truncated]),
            Ok(())
        );

        let refusal =
            write_message(Some(&completed), &completed, &[MessageRegister::Text]).unwrap_err();
        assert_eq!(refusal.code(), "message-final");
        assert_eq!(
            refusal.to_string(),
            "the turn is completed, so its text stands"
        );
    }
}
