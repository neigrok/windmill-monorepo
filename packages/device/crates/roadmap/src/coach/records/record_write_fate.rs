use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::coach::{CoachMessage, CoachWriteFate, MessageRole, Payload, WriteFateKind};
use product_roadmap::ids::{MessageId, WriteFateId};
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::facts::ReceiptFacts;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// What became of a write after its turn ended, so its receipt says so on every device. A receipt keeps the first fate it has.
#[derive(Clone)]
pub struct RecordWriteFate {
    message: MessageId,
    receipt: u64,
    fate: WriteFateKind,
    code: Option<String>,
}

impl RecordWriteFate {
    pub fn new(message: MessageId, receipt: u64, fate: WriteFateKind) -> RecordWriteFate {
        RecordWriteFate {
            message,
            receipt,
            fate,
            code: None,
        }
    }

    pub fn with_code(self, code: Option<String>) -> RecordWriteFate {
        RecordWriteFate { code, ..self }
    }

    // One it cannot read keeps its place among the receipts, so a fate names the one it is of.
    pub fn decision(
        &self,
        message: Option<&CoachMessage>,
        fates: &[CoachWriteFate],
        minted: WriteFateId,
    ) -> Decision<Result<WriteFateId, RecordRefusal>> {
        let coach = message.filter(|message| message.role() == Some(MessageRole::Coach));
        let receipts = coach.and_then(CoachMessage::receipts).map(Payload::as_str);
        let receipts = receipts.and_then(|receipts| Json::parse(receipts.as_bytes()).ok());
        let receipts = receipts.as_ref().and_then(Json::as_array).map_or(0, <[Json]>::len);
        let held = u64::try_from(receipts.min(ReceiptFacts::MAX)).unwrap_or_default();
        if self.receipt >= held {
            return Decision::new(Err(RecordRefusal::GoneMessage(self.message.clone())), None);
        }

        let kept = fates.iter().filter(|fate| fate.receipt() == Some(self.receipt));
        if let Some(kept) = kept.map(CoachWriteFate::id).min() {
            return Decision::new(Ok(kept.clone()), None);
        }

        let text = |text: &str| Json::String(text.into());
        let id = RecordId::named(minted.as_str());
        let fate = RecordWrite::create(DrawnRecord::WRITE_FATE, id)
            .with_value("messageId", text(self.message.as_str()))
            .with_value("receipt", Json::Number(Number::count(self.receipt)))
            .with_value("fate", text(self.fate.name()))
            .with_value("code", self.code.as_deref().map_or(Json::Null, text));
        Decision::new(
            Ok(minted),
            Some((RoadmapScope::Account, Draft::new().with(fate))),
        )
    }
}

impl RoadmapAct for RecordWriteFate {
    type Made = Result<WriteFateId, RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let mut reading = CoachReading::new(&mut reading);
        let message = reading.message(&self.message)?;
        let fates = reading.write_fates(&self.message)?;

        let mint = IdMint::new(RoadmapScope::Account, DrawnRecord::WRITE_FATE);
        let minted = mint.id(desk, |id| WriteFateId::new(id).ok())?;
        Ok(self.decision(message.as_ref(), &fates, minted))
    }
}
