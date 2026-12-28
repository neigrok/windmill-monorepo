use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::coach::CoachMessage;
use product_roadmap::ids::{ProposalId, ThreadId};
use sync_core::id::RecordId;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::picture::CoachPicture;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// A conversation goes with what it proposed, and waits until its Undo is gone. Its messages follow it on the server, and what only this phone kept of it goes at once.
pub struct DeleteConversation {
    thread: ThreadId,
}

impl DeleteConversation {
    // The kind of row that keeps the words a proposal replaced.
    const REPLACED: &'static str = "replaced";

    pub fn new(thread: ThreadId) -> DeleteConversation {
        DeleteConversation { thread }
    }

    pub fn replaced_key(proposal: &ProposalId) -> String {
        format!("{}:{}", DeleteConversation::REPLACED, proposal.as_str())
    }

    pub fn decision(
        &self,
        is_drawn: bool,
        messages: &[CoachMessage],
        proposals: &[ProposalId],
        replaced: &[String],
    ) -> Decision<Result<(), RecordRefusal>> {
        if !is_drawn {
            return Decision::new(Err(RecordRefusal::GoneThread(self.thread.clone())), None);
        }

        let delete = |type_name, id: &str| RecordWrite::delete(type_name, RecordId::named(id));
        let draft = Draft::new().with(delete(DrawnRecord::THREAD, self.thread.as_str()));
        let draft = proposals.iter().fold(draft, |draft, proposal| {
            draft.with(delete(DrawnRecord::PROPOSAL, proposal.as_str()))
        });

        let pictures = CoachPicture::kept_rows(&messages.iter().collect::<Vec<_>>());
        let rows = pictures.iter().chain(replaced);
        let draft = rows.fold(draft, |draft, key| draft.with_device_row(key, None));
        Decision::new(Ok(()), Some((RoadmapScope::Account, draft.held())))
    }
}

impl RoadmapAct for DeleteConversation {
    type Made = Result<(), RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let mut held = CoachReading::new(&mut reading);
        let is_drawn = held.thread(&self.thread)?.is_some();
        let messages = held.messages(&self.thread, ViewKind::Stored)?;
        let proposals = held.proposal_ids(&self.thread)?;

        let replaced = proposals.iter().map(DeleteConversation::replaced_key);
        let replaced = reading.held_rows(replaced.map(Box::from).collect())?;
        let replaced: Vec<String> = replaced.into_iter().map(String::from).collect();
        Ok(self.decision(is_drawn, &messages, &proposals, &replaced))
    }
}
