use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::coach::{CoachMessage, MessageRole, ProposalState};
use product_roadmap::ids::{MessageId, ProposalId, TreeId};
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::coach::proposals::held_proposal::{HeldProposal, HeldProposals};
use crate::coach::proposals::propose::MintedProposal;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::drawn::DrawnRecord;

// A proposal as its record begins: it waits for the person, Coach's message names it, and the one its roadmap had until now is replaced.
pub struct MintedRecord {
    id: ProposalId,
    tree: TreeId,
}

impl MintedRecord {
    pub fn new(id: ProposalId, tree: TreeId) -> MintedRecord {
        MintedRecord { id, tree }
    }

    pub fn draft(
        &self,
        named: &MessageId,
        message: Option<&CoachMessage>,
        minted: &MintedProposal,
        proposals: &HeldProposals,
    ) -> Result<Draft, RecordRefusal> {
        let message = message.filter(|message| message.role() == Some(MessageRole::Coach));
        let of_thread = message.and_then(|message| Some((message, message.thread()?)));
        let Some((message, thread)) = of_thread else {
            return Err(RecordRefusal::GoneMessage(named.clone()));
        };

        let text = |text: &str| Json::String(text.into());
        let record = RecordWrite::create(DrawnRecord::PROPOSAL, RecordId::named(self.id.as_str()))
            .with_value("base", minted.base().clone())
            .with_value("changes", minted.changes().clone())
            .with_value("messageId", text(message.id().as_str()))
            .with_value("state", text(ProposalState::Pending.name()))
            .with_value("threadId", text(thread.as_str()))
            .with_value("treeId", text(&self.tree.text()));
        let message = RecordId::named(message.id().as_str());
        let named = RecordWrite::update(DrawnRecord::MESSAGE, message)
            .with_value("proposalId", text(self.id.as_str()));
        let draft = Draft::new().with(record).with(named);

        let pending = proposals.every_pending(self.tree).into_iter();
        let mut overtaken: Vec<&ProposalId> = pending.map(HeldProposal::id).collect();
        overtaken.sort();
        Ok(overtaken.into_iter().fold(draft, |draft, id| {
            draft.with(HeldProposal::moved(id, ProposalState::Replaced))
        }))
    }
}
