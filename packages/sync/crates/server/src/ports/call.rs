use std::collections::BTreeMap;
use std::future::Future;

use sync_core::clock::EpochMs;
use sync_core::id::{ScopeRef, TreeId};
use sync_core::json::{Json, Object};

use crate::errors::RuleError;
use crate::ports::product::{CallNote, Locked};

// One admit of a server-origin call: what it opens, then what it writes there.
pub trait IntentBuilder<T>: Send + Sync {
    // What admission locks and checks access by, known before anything is read.
    fn initial(&self) -> Initial<'_>;

    // The intent built from what those locks hold, after the access check and the call's replay.
    fn build<L: Locked<T>>(
        &self,
        server_now: EpochMs,
        locked: &mut L,
    ) -> impl Future<Output = Result<Built, RuleError>> + Send;
}

// A builder's initial intent: one whole, or the scope to write, the trees to hold for it and its caller's own it reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Initial<'b> {
    Intent(&'b Json),
    Scope {
        scope: &'b ScopeRef,
        trees: &'b [TreeId],
        own: &'b [ScopeRef],
    },
}

// A builder's decision: its initial intent, another, its own deltas or none; only the last two carry a `detail`.
#[derive(Clone, Debug, PartialEq)]
pub enum Built {
    Initial,
    Intent(Json),
    Deltas(BuiltDeltas),
    Nothing { detail: Option<Json> },
}

// Deltas and guards a builder wrote for the scope it opened, as the wire writes them, and its detail.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltDeltas {
    deltas: Vec<Json>,
    guards: Vec<Json>,
    detail: Option<Json>,
}

impl BuiltDeltas {
    pub fn new(deltas: Vec<Json>) -> Self {
        Self {
            deltas,
            guards: Vec::new(),
            detail: None,
        }
    }

    pub fn with_guards(self, guards: Vec<Json>) -> Self {
        Self { guards, ..self }
    }

    pub fn with_detail(self, detail: Json) -> Self {
        Self {
            detail: Some(detail),
            ..self
        }
    }

    pub fn detail(&self) -> Option<&Json> {
        self.detail.as_ref()
    }

    // The intent they make in the scope opened, which calls no command.
    pub fn to_intent(&self, scope: &ScopeRef) -> Json {
        let members = BTreeMap::from([
            (Box::from("scope"), Json::String(scope.to_string().into())),
            (Box::from("d"), Json::Array(self.deltas.clone().into())),
            (Box::from("guard"), Json::Array(self.guards.clone().into())),
        ]);
        Json::Object(Object::new(members))
    }
}

// An intent known whole before any lock, as a replica or a call sends one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixedIntent<'i> {
    intent: &'i Json,
}

impl<'i> FixedIntent<'i> {
    pub fn new(intent: &'i Json) -> Self {
        Self { intent }
    }
}

impl<T> IntentBuilder<T> for FixedIntent<'_> {
    fn initial(&self) -> Initial<'_> {
        Initial::Intent(self.intent)
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        _locked: &mut L,
    ) -> Result<Built, RuleError> {
        Ok(Built::Initial)
    }
}

// A call's admits in order, at least one: each later one is rebuilt from the results before it.
pub trait CallAdmits<T>: Send + Sync {
    type Builder: IntentBuilder<T>;

    // What every commit of the call hands the product's projection, unread by the engine.
    fn note(&self) -> Option<&CallNote>;

    fn first(&self) -> Self::Builder;

    // The admit after these results, new and replayed ones alike, or none to end the call.
    fn next(&self, results: &[Json]) -> Option<Self::Builder>;
}

// Admits known before the call runs.
#[derive(Clone, Debug, PartialEq)]
pub struct InOrder<B> {
    first: B,
    later: Vec<B>,
    note: Option<CallNote>,
}

impl<B> InOrder<B> {
    pub fn new(first: B) -> Self {
        Self {
            first,
            later: Vec::new(),
            note: None,
        }
    }

    pub fn with_note(self, note: CallNote) -> Self {
        Self {
            note: Some(note),
            ..self
        }
    }

    pub fn then(mut self, builder: B) -> Self {
        self.later.push(builder);
        self
    }
}

impl<T, B: IntentBuilder<T> + Clone> CallAdmits<T> for InOrder<B> {
    type Builder = B;

    fn note(&self) -> Option<&CallNote> {
        self.note.as_ref()
    }

    fn first(&self) -> B {
        self.first.clone()
    }

    fn next(&self, results: &[Json]) -> Option<B> {
        let admitted = results.len().checked_sub(1)?;
        self.later.get(admitted).cloned()
    }
}
