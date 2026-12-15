use std::future::Future;

use sync_core::clock::EpochMs;
use sync_core::id::{ScopeRef, TreeId};
use sync_core::json::Json;

use crate::errors::RuleError;
use crate::ports::product::Locked;

// One admit of a server-origin call (engine.md §6.3): what it opens, then what it writes there.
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

// A builder's initial intent: one already whole, or the scope to write and the trees to hold for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Initial<'b> {
    Intent(&'b Json),
    Scope {
        scope: &'b ScopeRef,
        trees: &'b [TreeId],
    },
}

// What a builder decided: its initial intent, another of the same scope, or no write. A `detail`, what
// it read or minted for its result and later admits, stands in place of its command's.
#[derive(Clone, Debug, PartialEq)]
pub enum Built {
    Initial,
    Intent { intent: Json, detail: Option<Json> },
    Nothing { detail: Option<Json> },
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

    fn first(&self) -> Self::Builder;

    // The admit after these results, new and replayed ones alike, or none to end the call.
    fn next(&self, results: &[Json]) -> Option<Self::Builder>;
}

// Admits known before the call runs.
#[derive(Clone, Debug, PartialEq)]
pub struct InOrder<B> {
    first: B,
    later: Vec<B>,
}

impl<B> InOrder<B> {
    pub fn new(first: B) -> Self {
        Self {
            first,
            later: Vec::new(),
        }
    }

    pub fn then(mut self, builder: B) -> Self {
        self.later.push(builder);
        self
    }
}

impl<T, B: IntentBuilder<T> + Clone> CallAdmits<T> for InOrder<B> {
    type Builder = B;

    fn first(&self) -> B {
        self.first.clone()
    }

    fn next(&self, results: &[Json]) -> Option<B> {
        let admitted = results.len().checked_sub(1)?;
        self.later.get(admitted).cloned()
    }
}
