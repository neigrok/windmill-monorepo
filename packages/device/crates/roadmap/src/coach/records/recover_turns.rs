use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::coach::MessageState;
use product_roadmap::ids::ReplicaId;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::running_mark::RunningMark;
use crate::coach::records::turn_message::TurnMessage;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// A turn this phone marks, with its answer so far, or none where the turn is this phone's no more: its message is gone, or was ended.
#[derive(Clone)]
pub struct RecoveredTurn {
    mark: RunningMark,
    text: Option<String>,
}

impl RecoveredTurn {
    pub fn mark(&self) -> &RunningMark {
        &self.mark
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
}

// The turns this phone left running, by its own rows. A row that names no round is let go of, and an answer it left running is called interrupted, since nothing would end it. So is one that another replica runs where nobody is signed in: it came with a copy of its phone, and no other device can end it here.
#[derive(Clone)]
pub struct RecoverTurns;

impl RecoverTurns {
    // Over each row in the order of its key, with the message it names where it names one.
    pub fn decision(
        &self,
        rows: Vec<(String, Option<TurnMessage>)>,
        is_signed_in: bool,
    ) -> Decision<Vec<RecoveredTurn>> {
        let mut turns = Vec::new();
        let mut draft = Draft::new();
        for (key, turn) in rows {
            let mark = turn.as_ref().and_then(TurnMessage::mark);
            let is_ours = turn.as_ref().is_some_and(TurnMessage::is_ours);
            let is_unmarked = is_ours && mark.is_none();
            let coach = turn.as_ref().and_then(|turn| turn.coach().ok());
            let text = coach.map(|coach| coach.text().unwrap_or_default().to_owned());

            let stranded = turn.filter(|turn| {
                let is_copied = !is_signed_in && turn.runs_elsewhere();
                let is_open = turn.coach().is_ok_and(|coach| !coach.turn_ended());
                is_copied || is_unmarked && is_open
            });
            if let Some(turn) = stranded {
                let interrupted = Json::String(MessageState::Interrupted.name().into());
                let id = RecordId::named(turn.id().as_str());
                let update = RecordWrite::update(DrawnRecord::MESSAGE, id);
                draft = draft.with(update.with_value("state", interrupted));
            }

            match mark {
                Some(mark) => turns.push(RecoveredTurn {
                    mark,
                    text: text.filter(|_| is_ours),
                }),
                None => draft = draft.with_device_row(&key, None),
            }
        }

        let written = (!draft.is_empty()).then_some((RoadmapScope::Account, draft));
        Decision::new(turns, written)
    }
}

impl RoadmapAct for RecoverTurns {
    type Made = Vec<RecoveredTurn>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let replica = ReplicaId::new(desk.head().replica().as_str());
        let mut reading = RoadmapReading::new(desk.store())?;
        let is_signed_in = reading.is_signed_in();
        let mut reading = CoachReading::new(&mut reading);

        let mut rows = Vec::new();
        for row in reading.rows(RunningMark::KIND)? {
            let turn = match RunningMark::message_id(row.row_key()) {
                Some(message) => Some(reading.turn_message(&message, replica.clone())?),
                None => None,
            };
            rows.push((row.row_key().to_owned(), turn));
        }
        Ok(self.decision(rows, is_signed_in))
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::coach::{CoachMessage, MessageRole};
    use product_roadmap::ids::MessageId;

    use super::*;
    use crate::cases::{CaseRecord, Segment};

    // The account holds the turn, so the phone that runs it is the one to end it.
    #[test]
    fn a_turn_that_came_with_a_copy_is_ended_only_where_nobody_is_signed_in() {
        let id = MessageId::new("coach000000001").unwrap();
        let key = RunningMark::key(&id);
        let copied = || {
            let message = CoachMessage::new(id.clone(), None, MessageState::Running)
                .with_present(true)
                .with_role(Some(MessageRole::Coach))
                .with_replica(Some(ReplicaId::new("the old phone")));
            let new_phone = ReplicaId::new("the new phone");
            let turn = TurnMessage::new(id.clone(), Some(message), None, new_phone);
            vec![(key.clone(), Some(turn))]
        };
        let registry = CaseRecord::registry();
        let segment = |draft: Draft| Segment::new(&registry, RoadmapScope::Account, draft);
        let written = |is_signed_in: bool| {
            let decided = RecoverTurns.decision(copied(), is_signed_in);
            let (turns, written, _) = decided.into_parts();
            assert!(turns.is_empty());
            segment(written.unwrap().1)
        };

        let let_go = Draft::new().with_device_row(&key, None);
        assert_eq!(written(true), segment(let_go.clone()));

        let interrupted = Json::String("interrupted".into());
        let ended = RecordWrite::update("coachMessage", RecordId::named(id.as_str()));
        let ended = let_go.with(ended.with_value("state", interrupted));
        assert_eq!(written(false), segment(ended));
    }
}
