use sync_core::clock::EpochMs;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, GestureId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::seq::IntentNumber;

use crate::admission::requests::CallPart;
use crate::admission::shape::Intent;
use crate::ports::product::{CallNote, Origin};

// Who sends an intent, as step 3.3 locks it and step 16 keeps its answer: a replica by `n`, or a call's part or none.
#[derive(Clone, Copy, Debug)]
pub enum Sender<'c> {
    Replica {
        replica: ReplicaId,
        n: IntentNumber,
        digest: PayloadDigest,
    },
    Call {
        gesture: &'c GestureId,
        part: Option<CallPart<'c>>,
        note: Option<&'c CallNote>,
    },
}

// One admission as each step reads it: its caller, its sender as a product sees it, and its one `serverNow`.
#[derive(Clone, Debug)]
pub struct Admission<'c> {
    caller: &'c AccountId,
    sender: Sender<'c>,
    origin: Origin,
    server_now: EpochMs,
}

impl<'c> Admission<'c> {
    pub fn new(caller: &'c AccountId, sender: Sender<'c>, server_now: EpochMs) -> Self {
        let origin = match &sender {
            Sender::Replica { replica, n, .. } => Origin::Replica {
                replica: *replica,
                n: *n,
            },
            Sender::Call { part, .. } => Origin::Server {
                request: part.map(|part| part.key().id().clone()),
            },
        };

        Self {
            caller,
            sender,
            origin,
            server_now,
        }
    }

    // A replica's intent, known by its number and its digest.
    pub fn numbered(
        caller: &'c AccountId,
        replica: &ReplicaId,
        n: IntentNumber,
        intent: &Json,
        server_now: EpochMs,
    ) -> Self {
        let sender = Sender::Replica {
            replica: *replica,
            n,
            digest: PayloadDigest::new(&Canonical::new(intent)),
        };
        Self::new(caller, sender, server_now)
    }

    pub fn caller(&self) -> &'c AccountId {
        self.caller
    }

    pub fn sender(&self) -> &Sender<'c> {
        &self.sender
    }

    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    pub fn note(&self) -> Option<&'c CallNote> {
        match self.sender {
            Sender::Replica { .. } => None,
            Sender::Call { note, .. } => note,
        }
    }

    pub fn server_now(&self) -> EpochMs {
        self.server_now
    }

    // Every intent of a call carries the call's gesture, whatever it names; a replica's keeps its own.
    pub fn signed(&self, intent: Intent) -> Intent {
        match &self.sender {
            Sender::Replica { .. } => intent,
            Sender::Call { gesture, .. } => intent.with_gesture(Some((*gesture).clone())),
        }
    }
}
