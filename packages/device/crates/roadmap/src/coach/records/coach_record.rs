use product_roadmap::coach::{
    CoachMessage, CoachProposal, CoachThread, CoachWriteFate, MessageRole, MessageState, Payload,
    ProposalState, WriteFateKind,
};
use product_roadmap::ids::{
    MessageId, ProposalId, ReplicaId, StepId, ThreadId, TreeId, WriteFateId,
};
use product_roadmap::time::EpochMillis;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::number::Number;

use crate::coach::proposals::held_proposal::HeldProposal;
use crate::drawn::DrawnRecord;
use crate::errors::Unreadable;

// A record of Coach's as the phone draws it, read into roadmap's own values.
pub struct CoachRecord<'d, 'r> {
    drawn: &'d DrawnRecord<'r>,
}

impl<'d, 'r> CoachRecord<'d, 'r> {
    pub fn new(drawn: &'d DrawnRecord<'r>) -> CoachRecord<'d, 'r> {
        CoachRecord { drawn }
    }

    pub fn thread(&self) -> Result<CoachThread, Unreadable> {
        let type_name = DrawnRecord::THREAD;
        let id = ThreadId::new(&self.drawn.id(type_name)?);
        let id = id.map_err(|_| Unreadable::Id { type_name })?;
        let tree = self.drawn.text(type_name, "treeId")?.map(TreeId::new).transpose();
        let tree = tree.map_err(|_| Unreadable::Field {
            type_name,
            field: "treeId",
        })?;
        let step = self.drawn.text(type_name, "stepId")?;
        let title = self.drawn.text(type_name, "title")?;

        Ok(CoachThread::new(id, tree)
            .with_present(self.drawn.record().is_alive())
            .with_step(step.and_then(|step| StepId::new(step).ok()))
            .with_title(title.map(str::to_owned)))
    }

    // A message that states no turn is a person's, or Coach's as its answer begins.
    pub fn message(&self) -> Result<CoachMessage, Unreadable> {
        let type_name = DrawnRecord::MESSAGE;
        let id = MessageId::new(&self.drawn.id(type_name)?);
        let id = id.map_err(|_| Unreadable::Id { type_name })?;
        let state = match self.drawn.text(type_name, "state")? {
            None => MessageState::Running,
            Some(name) => {
                let state = MessageState::all().into_iter().find(|state| state.name() == name);
                state.ok_or(Unreadable::Field {
                    type_name,
                    field: "state",
                })?
            }
        };
        let role = self.drawn.text(type_name, "role")?;
        let role =
            role.and_then(|name| MessageRole::all().into_iter().find(|role| role.name() == name));

        let at = self.count("at").map(EpochMillis::new);
        let is_truncated = self.drawn.value("truncated").and_then(Json::as_bool);
        Ok(CoachMessage::new(
            id,
            self.named(type_name, "threadId", |id| ThreadId::new(id).ok())?,
            state,
        )
        .with_present(self.drawn.record().is_alive())
        .with_role(role)
        .with_replica(self.drawn.text(type_name, "replica")?.map(ReplicaId::new))
        .with_text(self.drawn.text(type_name, "text")?.map(str::to_owned))
        .with_truncated(is_truncated.unwrap_or(false))
        .with_refusal(self.drawn.text(type_name, "refusal")?.map(str::to_owned))
        .with_calls(self.payload("calls"))
        .with_receipts(self.payload("receipts"))
        .with_proposal(self.named(type_name, "proposalId", |id| ProposalId::new(id).ok())?)
        .with_pictures(self.payload("pictures"))
        .with_at(at))
    }

    // The id of an answer that is still being written, as far as is known here. None of any other message, one this build cannot read among them.
    pub fn running_answer(&self) -> Option<MessageId> {
        let message = self.message().ok()?;
        let is_answer = message.role() == Some(MessageRole::Coach);
        let is_running = message.state() == MessageState::Running;

        (is_answer && is_running).then(|| message.id().clone())
    }

    pub fn write_fate(&self) -> Result<CoachWriteFate, Unreadable> {
        let type_name = DrawnRecord::WRITE_FATE;
        let id = WriteFateId::new(&self.drawn.id(type_name)?);
        let id = id.map_err(|_| Unreadable::Id { type_name })?;
        let fate = self.drawn.text(type_name, "fate")?;
        let fate =
            fate.and_then(|name| WriteFateKind::all().into_iter().find(|fate| fate.name() == name));
        let code = self.drawn.text(type_name, "code")?;

        Ok(CoachWriteFate::new(
            id,
            self.named(type_name, "messageId", |id| MessageId::new(id).ok())?,
        )
        .with_present(self.drawn.record().is_alive())
        .with_receipt(self.count("receipt"))
        .with_fate(fate)
        .with_code(code.map(str::to_owned)))
    }

    pub fn proposal_id(&self) -> Result<ProposalId, Unreadable> {
        let type_name = DrawnRecord::PROPOSAL;

        ProposalId::new(&self.drawn.id(type_name)?).map_err(|_| Unreadable::Id { type_name })
    }

    pub fn proposal(&self) -> Result<HeldProposal, Unreadable> {
        let type_name = DrawnRecord::PROPOSAL;
        let state = self.drawn.text(type_name, "state")?;
        let state = state.unwrap_or(ProposalState::Pending.name());
        let state = ProposalState::all().into_iter().find(|known| known.name() == state);
        let undone = self.drawn.value("undone").and_then(Json::as_bool);

        let proposal = CoachProposal::new(
            self.proposal_id()?,
            self.named(type_name, "threadId", |id| ThreadId::new(id).ok())?,
            self.named(type_name, "treeId", |id| TreeId::new(id).ok())?,
        )
        .with_present(self.drawn.record().is_alive())
        .with_message(self.named(type_name, "messageId", |id| MessageId::new(id).ok())?)
        .with_base(self.payload("base"))
        .with_changes(self.payload("changes"))
        .with_state(state.ok_or(Unreadable::Field {
            type_name,
            field: "state",
        })?)
        .with_undone(undone.unwrap_or(false));
        Ok(HeldProposal::new(proposal, self.drawn.born()))
    }

    fn named<I>(
        &self,
        type_name: &'static str,
        field: &'static str,
        read: fn(&str) -> Option<I>,
    ) -> Result<Option<I>, Unreadable> {
        let Some(named) = self.drawn.text(type_name, field)? else {
            return Ok(None);
        };

        read(named).map(Some).ok_or(Unreadable::Field { type_name, field })
    }

    fn count(&self, field: &str) -> Option<u64> {
        self.drawn.value(field).and_then(Json::as_number).and_then(Number::safe_count)
    }

    fn payload(&self, field: &str) -> Option<Payload> {
        self.drawn.value(field).map(|value| Payload::new(Canonical::new(value).as_str()))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::cases::CaseRecord;

    // Any other message would be looked at again each minute, and for nothing.
    #[test]
    fn only_an_answer_that_still_runs_may_have_been_left_by_its_phone() {
        let stamped = |value: &str| json!([value, "1000:0:r_aaaaaaaaaaaa"]);
        let said = |id: &str, fields: Value| {
            json!({
                "t": "coachMessage", "id": id, "seq": 1, "born": "1000:0:r_aaaaaaaaaaaa",
                "life": stamped("alive"), "f": fields,
            })
        };
        let answer = |state: &str| json!({"role": stamped("coach"), "state": stamped(state)});
        let rows = [
            said("question0001", json!({"role": stamped("person")})),
            said("begun0000001", json!({"role": stamped("coach")})),
            said("running00001", answer("running")),
            said("completed001", answer("completed")),
            said("interrupted1", answer("interrupted")),
        ];

        let registry = CaseRecord::registry();
        let records = rows.iter().map(|row| CaseRecord::new(&registry, row, &[]));
        let answers = records.filter_map(|row| CoachRecord::new(&row.drawn()).running_answer());

        let running: Vec<String> = answers.map(|answer| answer.as_str().to_owned()).collect();
        assert_eq!(running, ["begun0000001", "running00001"]);
    }
}
