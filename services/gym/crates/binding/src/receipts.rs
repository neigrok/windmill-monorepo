use std::future::Future;

use domain::commands::save_note::{FirstSave, NotePlace, SaveNote};
use domain::commands::update_movement::UpdateMovement;
use domain::ids::{NoteId, RoutineProposalId, WorkoutId, WorkoutProposalId};
use domain::workout::LoggedSet;
use sync_core::id::AccountId;
use sync_core::json::{Json, ObjectBuilder};
use sync_server::errors::StoreFault;

use crate::request_hash::RequestHash;
use crate::wire::WireJson;

// What a receipt is kept for: each call or record that may be sent again after its first answer was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReceiptKind {
    Start,
    Import,
    Correction,
    RoutineProposal,
    WorkoutProposal,
    Set,
    Note,
    Movement,
}

impl ReceiptKind {
    pub const ALL: [ReceiptKind; 8] = [
        ReceiptKind::Start,
        ReceiptKind::Import,
        ReceiptKind::Correction,
        ReceiptKind::RoutineProposal,
        ReceiptKind::WorkoutProposal,
        ReceiptKind::Set,
        ReceiptKind::Note,
        ReceiptKind::Movement,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ReceiptKind::Start => "start",
            ReceiptKind::Import => "import",
            ReceiptKind::Correction => "correction",
            ReceiptKind::RoutineProposal => "proposal",
            ReceiptKind::WorkoutProposal => "workout_proposal",
            ReceiptKind::Set => "set",
            ReceiptKind::Note => "note",
            ReceiptKind::Movement => "movement",
        }
    }
}

// What the first call asked for. A receipt C++ kept without its request holds the hash its doors made instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestDigest {
    Request(RequestHash),
    Door(RequestHash),
}

impl RequestDigest {
    // What marks a door's hash where it is stored; a request's own stands bare.
    const DOOR_MARK: &'static [u8] = b"door:";

    pub fn new(stored: &[u8]) -> Option<Self> {
        if let Ok(hashed) = stored.try_into() {
            return Some(Self::Request(RequestHash::new(hashed)));
        }

        let hashed = stored.strip_prefix(Self::DOOR_MARK)?.try_into().ok()?;
        Some(Self::Door(RequestHash::new(hashed)))
    }

    pub fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Request(hash) => hash.bytes().to_vec(),
            Self::Door(hash) => [Self::DOOR_MARK, hash.bytes()].concat(),
        }
    }
}

// The answer a repeat gets: what was asked, where it must ask the same, and what came of it, where that is told again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    kind: ReceiptKind,
    id: Box<str>,
    digest: Option<RequestDigest>,
    result: Option<Box<str>>,
}

impl Receipt {
    pub fn new(
        kind: ReceiptKind,
        id: &str,
        digest: Option<RequestDigest>,
        result: Option<&str>,
    ) -> Self {
        Self {
            kind,
            id: id.into(),
            digest,
            result: result.map(Box::from),
        }
    }

    // A start under this id is answered by the workout it began or joined.
    pub fn start(called: &WorkoutId, resolved: &WorkoutId) -> Self {
        Self::new(
            ReceiptKind::Start,
            called.as_str(),
            None,
            Some(resolved.as_str()),
        )
    }

    pub fn import(workout: &WorkoutId, request: &Json) -> Self {
        let digest = RequestDigest::Request(RequestHash::canonical(request));
        Self::new(ReceiptKind::Import, workout.as_str(), Some(digest), None)
    }

    pub fn correction(request_id: &str, workout: &WorkoutId, request: &Json) -> Self {
        let digest = RequestDigest::Request(RequestHash::canonical(request));
        Self::new(
            ReceiptKind::Correction,
            request_id,
            Some(digest),
            Some(workout.as_str()),
        )
    }

    pub fn routine_proposal(applied: &RoutineProposalId) -> Self {
        Self::new(ReceiptKind::RoutineProposal, applied.as_str(), None, None)
    }

    pub fn workout_proposal(applied: &WorkoutProposalId) -> Self {
        Self::new(ReceiptKind::WorkoutProposal, applied.as_str(), None, None)
    }

    // A set as it was first logged, by a phone or a door alike, so either can send it again through the other.
    pub fn set(set: &LoggedSet) -> Self {
        let request = WireJson::performed_set(set);
        let digest = RequestDigest::Request(RequestHash::set(&request, set.workout().as_str()));
        Self::new(ReceiptKind::Set, set.id().as_str(), Some(digest), None)
    }

    // Of the text its hash alone, so a deleted note is gone from here too, and what else its answer said: the place.
    pub fn note(save: &SaveNote, place: &NotePlace) -> Self {
        let answered = format!("{} {}", place.position(), place.note().as_str());
        Self::new(
            ReceiptKind::Note,
            save.id().as_str(),
            Some(RequestDigest::Request(Self::note_hash(save))),
            Some(&answered),
        )
    }

    pub fn note_hash(save: &SaveNote) -> RequestHash {
        let request = ObjectBuilder::new()
            .str("title", save.title().as_str())
            .str("body", save.body())
            .object();
        RequestHash::canonical(&request)
    }

    // What the first save under this id came to, beside the one asked for now.
    pub fn first_save(&self, save: &SaveNote) -> Option<FirstSave> {
        let (position, note) = self.result()?.split_once(' ')?;
        let place = NotePlace::new(NoteId::new(note).ok()?, position.parse().ok()?);

        let asked = RequestDigest::Request(Self::note_hash(save));
        Some(FirstSave::new(place, self.digest == Some(asked)))
    }

    pub fn movement(request_id: &str, update: &UpdateMovement) -> Self {
        let digest = RequestDigest::Request(Self::movement_hash(update));
        Self::new(ReceiptKind::Movement, request_id, Some(digest), None)
    }

    pub fn movement_hash(update: &UpdateMovement) -> RequestHash {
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
        RequestHash::canonical(&request.object())
    }

    pub fn answers_update(&self, update: &UpdateMovement) -> bool {
        self.digest == Some(RequestDigest::Request(Self::movement_hash(update)))
    }

    pub fn kind(&self) -> ReceiptKind {
        self.kind
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn digest(&self) -> Option<&RequestDigest> {
        self.digest.as_ref()
    }

    pub fn result(&self) -> Option<&str> {
        self.result.as_deref()
    }

    pub fn answers_import(&self, request: &Json) -> bool {
        match self.digest {
            Some(RequestDigest::Request(held)) => held == RequestHash::canonical(request),
            Some(RequestDigest::Door(held)) => held == RequestHash::door_import(request),
            None => false,
        }
    }

    pub fn answers_correction(&self, workout: &WorkoutId, request: &Json) -> bool {
        let is_same_request = match self.digest {
            Some(RequestDigest::Request(held)) => held == RequestHash::canonical(request),
            Some(RequestDigest::Door(held)) => held == RequestHash::door_correction(request),
            None => false,
        };
        is_same_request && self.result() == Some(workout.as_str())
    }

    pub fn answers_logged(&self, set: &LoggedSet) -> bool {
        self.answers_set(&WireJson::performed_set(set), set.workout())
    }

    pub fn answers_set(&self, request: &Json, workout: &WorkoutId) -> bool {
        match self.digest {
            Some(RequestDigest::Request(held) | RequestDigest::Door(held)) => {
                held.holds_set(request, workout.as_str())
            }
            None => false,
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> Json {
        Json::parse(text.as_bytes()).unwrap()
    }

    // As the table gives it back: a door's hash under its mark, a request's own bare.
    fn stored(kind: ReceiptKind, digest: RequestDigest, result: Option<&str>) -> Receipt {
        Receipt::new(
            kind,
            "john-request-1",
            RequestDigest::new(&digest.bytes()),
            result,
        )
    }

    #[test]
    fn a_receipt_a_door_kept_answers_the_request_its_door_hashed_and_no_other() {
        let import = json(
            r#"{"id": "john-workout-1", "startedAt": 1700000000000, "finishedAt": 1700003600000,
                "sets": [{"id": "john-set-1", "exerciseId": "back-squat", "weightKg": 80, "reps": 5, "completedAt": 1700000300000}]}"#,
        );
        let longer = json(
            r#"{"id": "john-workout-1", "startedAt": 1700000000000, "finishedAt": 1700007200000, "sets": []}"#,
        );
        let kept = RequestDigest::Door(RequestHash::door_import(&import));
        let kept = stored(ReceiptKind::Import, kept, None);
        let answers = [&import, &longer].map(|request| kept.answers_import(request));
        assert_eq!(answers, [true, false]);

        let workout = WorkoutId::new("john-workout-1").unwrap();
        let other = WorkoutId::new("john-workout-2").unwrap();
        let correction = json(
            r#"{"sessionId": "john-workout-1", "requestId": "john-request-1", "startedAt": 1700000000000,
                "finishedAt": 1700003600000, "sets": [{"id": "john-set-1", "exerciseId": "back-squat", "weightKg": 80, "reps": 5, "completedAt": 1700000300000}]}"#,
        );
        let kept = RequestDigest::Door(RequestHash::door_correction(&correction));
        let kept = stored(ReceiptKind::Correction, kept, Some("john-workout-1"));
        let answers = [&workout, &other].map(|id| kept.answers_correction(id, &correction));
        assert_eq!(answers, [true, false]);
    }

    #[test]
    fn a_receipt_of_a_request_does_not_answer_by_a_doors_hash() {
        let import = json(
            r#"{"id": "john-workout-1", "startedAt": 1700000000000, "finishedAt": 1700003600000,
                "sets": [{"id": "john-set-1", "exerciseId": "back-squat", "weightKg": 80, "reps": 5, "completedAt": 1700000300000}]}"#,
        );
        let by_request = RequestDigest::Request(RequestHash::canonical(&import));
        let by_door = RequestDigest::Request(RequestHash::door_import(&import));

        let answers = [by_request, by_door]
            .map(|digest| stored(ReceiptKind::Import, digest, None).answers_import(&import));

        assert_eq!(answers, [true, false]);
        assert_eq!(RequestDigest::new(b"door:short"), None);
    }
}
