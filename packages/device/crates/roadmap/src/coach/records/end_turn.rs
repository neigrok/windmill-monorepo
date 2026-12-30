use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::coach::MessageState;
use product_roadmap::ids::{MessageId, ReplicaId};
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::facts::{CallFacts, ReceiptFacts};
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::running_mark::{CoachRun, RunningMark};
use crate::coach::records::show_text::ShowText;
use crate::coach::records::turn_message::TurnMessage;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// The code a turn that could not answer ends with, in the form its record takes: words in lower case, joined by hyphens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedBy(String);

impl EndedBy {
    pub fn new(code: &str) -> Result<EndedBy, RecordRefusal> {
        let code = code.replace('_', "-");
        let starts_with_a_letter = code.starts_with(|first: char| first.is_ascii_lowercase());
        let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        let is_word = |word: &str| !word.is_empty() && word.bytes().all(is_plain);
        if !starts_with_a_letter || !code.split('-').all(is_word) {
            return Err(RecordRefusal::NotACode);
        }

        Ok(EndedBy(code))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// How a turn ended, as its record is to hold it. What it does not know of its calls stays unsaid.
#[derive(Clone)]
pub struct RecordedEnd {
    state: MessageState,
    text: String,
    is_truncated: bool,
    refusal: Option<EndedBy>,
    calls: Option<Vec<Json>>,
    receipts: Option<Vec<Json>>,
}

impl RecordedEnd {
    pub fn new(state: MessageState, text: String) -> RecordedEnd {
        RecordedEnd {
            state,
            text,
            is_truncated: false,
            refusal: None,
            calls: None,
            receipts: None,
        }
    }

    pub fn with_truncated(self, is_truncated: bool) -> RecordedEnd {
        RecordedEnd {
            is_truncated,
            ..self
        }
    }

    pub fn with_refusal(self, refusal: Option<EndedBy>) -> RecordedEnd {
        RecordedEnd { refusal, ..self }
    }

    pub fn with_calls(self, calls: Option<Vec<Json>>) -> RecordedEnd {
        RecordedEnd { calls, ..self }
    }

    pub fn with_receipts(self, receipts: Option<Vec<Json>>) -> RecordedEnd {
        RecordedEnd { receipts, ..self }
    }
}

// The turn's end, and the end of the phone's row of it. One its writer ended before stays as it ended.
#[derive(Clone)]
pub struct EndTurn {
    message: MessageId,
    end: RecordedEnd,
}

impl EndTurn {
    pub fn new(message: MessageId, end: RecordedEnd) -> EndTurn {
        EndTurn { message, end }
    }

    pub fn decision(&self, turn: &TurnMessage) -> Decision<Result<(), RecordRefusal>> {
        let coach = match turn.coach() {
            Ok(coach) => coach,
            Err(refusal) => return Decision::new(Err(refusal), None),
        };
        if coach.turn_ended() {
            return Decision::new(Ok(()), None);
        }
        let bytes = self.end.text.len();
        if bytes > ShowText::MAX_BYTES {
            return Decision::new(Err(RecordRefusal::AnswerTooLong { bytes }), None);
        }

        let text = |text: &str| Json::String(text.into());
        let refusal = self.end.refusal.as_ref().map_or(Json::Null, |code| text(code.as_str()));
        let id = RecordId::named(self.message.as_str());
        let update = RecordWrite::update(DrawnRecord::MESSAGE, id)
            .with_value("state", text(self.end.state.name()))
            .with_value("text", text(&self.end.text))
            .with_value("truncated", Json::Bool(self.end.is_truncated))
            .with_value("refusal", refusal);

        // The writes that stand are told of from the phone's row, which outlives the process that made them.
        let runs = turn.mark().map(|mark| mark.runs().to_vec()).unwrap_or_default();
        let told = |facts: &Option<Vec<Json>>, of_run: fn(&CoachRun) -> Option<Json>| match facts {
            Some(facts) => Some(facts.clone()),
            None if runs.is_empty() && self.end.calls.is_none() => None,
            None => Some(runs.iter().filter_map(of_run).collect()),
        };
        let facts = [
            (
                "calls",
                told(&self.end.calls, |run| Some(run.facts().clone())).map(CallFacts::fitting),
            ),
            (
                "receipts",
                told(&self.end.receipts, CoachRun::told_receipt).map(ReceiptFacts::fitting),
            ),
        ];
        let update = facts.into_iter().fold(update, |update, (field, facts)| match facts {
            Some(facts) => update.with_value(field, Json::Array(facts.into())),
            None => update,
        });

        let draft = Draft::new().with(update);
        let draft = match turn.is_marked() {
            true => draft.with_device_row(&RunningMark::key(&self.message), None),
            false => draft,
        };
        Decision::new(Ok(()), Some((RoadmapScope::Account, draft)))
    }
}

impl RoadmapAct for EndTurn {
    type Made = Result<(), RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let replica = ReplicaId::new(desk.head().replica().as_str());
        let mut reading = RoadmapReading::new(desk.store())?;
        let turn = CoachReading::new(&mut reading).turn_message(&self.message, replica)?;

        Ok(self.decision(&turn))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_ends_by_a_code_in_the_form_its_record_takes() {
        let code = |code: &str| EndedBy::new(code).map(|code| code.as_str().to_owned());

        assert_eq!(
            code("subject_exhausted"),
            Ok("subject-exhausted".to_owned())
        );
        assert_eq!(code("host-fault"), Ok("host-fault".to_owned()));
        let none = ["", "Big task", "7-days", "-fault", "host--fault", "fault-"];
        assert_eq!(none.map(code), [const { Err(RecordRefusal::NotACode) }; 6]);
    }
}
