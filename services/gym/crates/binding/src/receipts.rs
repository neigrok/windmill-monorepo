use std::future::Future;

use product_gym::PRODUCT;
use product_gym::commands::create_movement::CreateMovement;
use product_gym::commands::create_routine::CreateRoutine;
use product_gym::commands::propose_routine::{ProposeRoutine, RoutineAsk};
use product_gym::commands::save_note::SaveNote;
use product_gym::commands::update_movement::UpdateMovement;
use product_gym::errors::IdError;
use product_gym::ids::{RoutineProposalId, WorkoutId, WorkoutProposalId};
use product_gym::workout::NotedSet;
use sync_core::digest::PayloadDigest;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_server::errors::{RuleError, StoreFault};

use crate::wire::WireJson;

// What a receipt is kept for: each record or call an id is sent for, which may be sent again after its answer was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReceiptKind {
    Start,
    Import,
    Correction,
    Set,
    Routine,
    RoutineProposal,
    AppliedRoutineProposal,
    AppliedWorkoutProposal,
    Movement,
    MovementEdit,
    Note,
}

impl ReceiptKind {
    pub const ALL: [ReceiptKind; 11] = [
        ReceiptKind::Start,
        ReceiptKind::Import,
        ReceiptKind::Correction,
        ReceiptKind::Set,
        ReceiptKind::Routine,
        ReceiptKind::RoutineProposal,
        ReceiptKind::AppliedRoutineProposal,
        ReceiptKind::AppliedWorkoutProposal,
        ReceiptKind::Movement,
        ReceiptKind::MovementEdit,
        ReceiptKind::Note,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ReceiptKind::Start => "start",
            ReceiptKind::Import => "import",
            ReceiptKind::Correction => "correction",
            ReceiptKind::Set => "set",
            ReceiptKind::Routine => "routine",
            ReceiptKind::RoutineProposal => "proposal",
            ReceiptKind::AppliedRoutineProposal => "applied_proposal",
            ReceiptKind::AppliedWorkoutProposal => "applied_workout_proposal",
            ReceiptKind::Movement => "movement",
            ReceiptKind::MovementEdit => "movement_edit",
            ReceiptKind::Note => "note",
        }
    }
}

// What was first sent under an id, by its digest alone, and the record it came to where that is not the id's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    kind: ReceiptKind,
    id: Box<str>,
    digest: Option<PayloadDigest>,
    result: Option<Box<str>>,
}

impl Receipt {
    pub fn new(
        kind: ReceiptKind,
        id: &str,
        digest: Option<PayloadDigest>,
        result: Option<&str>,
    ) -> Self {
        Self {
            kind,
            id: id.into(),
            digest,
            result: result.map(Box::from),
        }
    }

    pub fn sent(kind: ReceiptKind, id: &str, request: &Json) -> Self {
        let digest = PayloadDigest::new(&Canonical::new(request));
        Self::new(kind, id, Some(digest), None)
    }

    // Answered by the workout it began, its own, or by the one it joined.
    pub fn start(called: &WorkoutId, request: &Json) -> Self {
        Self::sent(ReceiptKind::Start, called.as_str(), request).with_result(called.as_str())
    }

    pub fn import(workout: &WorkoutId, request: &Json) -> Self {
        Self::sent(ReceiptKind::Import, workout.as_str(), request)
    }

    pub fn correction(request_id: &str, workout: &WorkoutId, request: &Json) -> Self {
        Self::sent(ReceiptKind::Correction, request_id, request).with_result(workout.as_str())
    }

    // A set as it was first logged, by a phone or a door alike, so either can send it again through the other.
    pub fn set(noted: &NotedSet) -> Self {
        let request = ObjectBuilder::new()
            .str("sessionId", noted.set().workout().as_str())
            .json("set", WireJson::performed_set(noted))
            .object();
        Self::sent(ReceiptKind::Set, noted.set().id().as_str(), &request)
    }

    pub fn routine(create: &CreateRoutine) -> Self {
        let routine = create.routine();
        let request = ObjectBuilder::new()
            .str("name", routine.name().as_str())
            .json("position", WireJson::count(routine.position()))
            .json("entries", WireJson::entries(routine.entries()))
            .object();
        Self::sent(ReceiptKind::Routine, routine.id().as_str(), &request)
    }

    pub fn routine_proposal(propose: &ProposeRoutine) -> Self {
        let ask = propose.ask();
        let request = ObjectBuilder::new()
            .str("routineId", propose.routine().as_str())
            .str("intent", ask.intent().name())
            .str("summary", propose.summary())
            .json("entries", WireJson::entries(ask.entries()));
        let request = match ask {
            RoutineAsk::Revise {
                name: Some(name), ..
            } => request.str("name", name.as_str()),
            RoutineAsk::Revise { name: None, .. } | RoutineAsk::Remove => request,
        };
        Self::sent(
            ReceiptKind::RoutineProposal,
            propose.id().as_str(),
            &request.object(),
        )
    }

    pub fn movement(create: &CreateMovement) -> Self {
        let movement = create.movement();
        let request = ObjectBuilder::new()
            .str("name", movement.name().as_str())
            .str("pattern", movement.pattern().name())
            .str("equipment", movement.equipment().name())
            .json("stepKg", WireJson::step(movement.step()))
            .object();
        Self::sent(ReceiptKind::Movement, movement.id().as_str(), &request)
    }

    pub fn movement_edit(request_id: &str, update: &UpdateMovement) -> Self {
        let request = ObjectBuilder::new().str("exerciseId", update.movement().as_str());
        let request = match update.name() {
            Some(name) => request.str("name", name.as_str()),
            None => request,
        };
        let request = match update.equipment() {
            Some(equipment) => request.str("equipment", equipment.name()),
            None => request,
        };
        let request = match update.load_count() {
            Some(load_count) => request.json("loadCount", WireJson::count(load_count.count())),
            None => request,
        };
        Self::sent(ReceiptKind::MovementEdit, request_id, &request.object())
    }

    pub fn note(save: &SaveNote) -> Self {
        let request = ObjectBuilder::new()
            .str("title", save.title().as_str())
            .str("body", save.body())
            .object();
        Self::sent(ReceiptKind::Note, save.id().as_str(), &request)
    }

    // A proposal is applied once, whatever a repeat sends beside its id.
    pub fn applied_routine_proposal(id: &RoutineProposalId) -> Self {
        Self::new(ReceiptKind::AppliedRoutineProposal, id.as_str(), None, None)
    }

    pub fn applied_workout_proposal(id: &WorkoutProposalId) -> Self {
        Self::new(ReceiptKind::AppliedWorkoutProposal, id.as_str(), None, None)
    }

    // Of a call another record than its id's answers: a start that joined, a note that stood already.
    pub fn with_result(self, id: &str) -> Self {
        Self {
            result: Some(id.into()),
            ..self
        }
    }

    pub fn kind(&self) -> ReceiptKind {
        self.kind
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn digest(&self) -> Option<&PayloadDigest> {
        self.digest.as_ref()
    }

    pub fn result(&self) -> Option<&str> {
        self.result.as_deref()
    }

    // The id of the record that answers the call.
    pub fn came_to<I>(&self, new: fn(&str) -> Result<I, IdError>) -> Result<I, RuleError> {
        let id = self.result.as_deref().unwrap_or(&self.id);
        new(id).map_err(|error| RuleError::Store(StoreFault::adapter(PRODUCT, &error)))
    }

    // Whether the same was sent before: `sent` is the receipt this call would leave.
    pub fn answers(&self, sent: &Receipt) -> bool {
        self.digest.is_some() && self.digest == sent.digest
    }
}

// `gym.receipts`, read a key at a time through the handle its caller holds.
pub trait ReceiptTable<H>: Send + Sync {
    fn find(
        &self,
        handle: &mut H,
        account: &AccountId,
        kind: ReceiptKind,
        id: &str,
    ) -> impl Future<Output = Result<Option<Receipt>, StoreFault>> + Send;

    // Receipts of first calls: one that stands already keeps the answer it gave.
    fn add(
        &self,
        handle: &mut H,
        account: &AccountId,
        receipts: &[Receipt],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    fn erase(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}
