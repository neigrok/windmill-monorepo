use std::collections::BTreeMap;
use std::future::Future;

use sync_core::clock::EpochMs;
use sync_core::id::{ScopeRef, TreeId as ScopeTree};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::limits::PUSH_MAX_BYTES;
use sync_server::admission::result::Admitted;
use sync_server::errors::RuleError;
use sync_server::ports::call::{Built, BuiltDeltas, CallAdmits, Initial, IntentBuilder};
use sync_server::ports::product::{IdState, Locked, ServerDelta};
use sync_server::refusal::RefusalCode;

use crate::codec::RecordCodec;
use crate::errors::{CallRefusal, StoredRefusal, UnreadAnswer};

// A server-origin call of several admits (engine.md §6.3): an opening that judges and plants, then its stages.
pub trait BuiltCall: Send + Sync {
    type Receipt: CallPart;
    type Stage: CallPart + PartialEq;
    type Refusal: Send + 'static;

    fn tool(&self) -> &'static str;

    fn args(&self) -> Json;

    fn scope(&self) -> &ScopeRef;

    fn trees(&self) -> &[ScopeTree];

    // The opening admit under its lock: every refusal the call may meet is made here, before anything is written.
    fn open<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        locked: &mut L,
    ) -> impl Future<Output = Result<Opened<Self::Receipt>, RuleError>> + Send;

    // The stages that follow the opening, in order, as the call stands now: a resend's list may lack a stage it ran.
    fn stages(&self, receipt: &Self::Receipt) -> Vec<Self::Stage>;

    fn stage_scope(&self, codec: &RecordCodec, stage: &Self::Stage) -> ScopeRef;

    // What the stage's scope lacks under its lock: none ends the stage.
    fn missing<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        stage: &Self::Stage,
        locked: &mut L,
    ) -> impl Future<Output = Result<Vec<ServerDelta>, RuleError>> + Send;

    // The call's own refusal as its opening stored it, or none where the stored refusal is not one it makes.
    fn refusal(&self, stored: &StoredRefusal) -> Option<Self::Refusal>;
}

// A value a call's stored parts carry, and read back on a resend.
pub trait CallPart: Sized + Clone + Send + Sync {
    fn to_json(&self) -> Json;

    fn decode(part: &Json) -> Option<Self>;
}

// The opening admit's deltas and the receipt the whole call answers.
pub struct Opened<R> {
    deltas: Vec<ServerDelta>,
    receipt: R,
}

impl<R> Opened<R> {
    pub fn new(deltas: Vec<ServerDelta>, receipt: R) -> Self {
        Self { deltas, receipt }
    }

    pub fn deltas(&self) -> &[ServerDelta] {
        &self.deltas
    }

    pub fn receipt(&self) -> &R {
        &self.receipt
    }
}

// What a call answered: its receipt, a refusal, or an answer no call of its kind gives.
#[derive(Clone, Debug, PartialEq)]
pub enum CallAnswer<R, F> {
    Done(R),
    Refused(CallRefusal<F>),
    Unread(UnreadAnswer),
}

// The library's admits of a `BuiltCall`: its parts store the receipt and each stage written, so a resend goes on.
pub struct BuiltAdmits<'c, C> {
    codec: &'c RecordCodec,
    call: &'c C,
}

impl<'c, C: BuiltCall> BuiltAdmits<'c, C> {
    pub fn new(codec: &'c RecordCodec, call: &'c C) -> Self {
        Self { codec, call }
    }

    pub fn answer(&self, admitted: &Admitted) -> CallAnswer<C::Receipt, C::Refusal> {
        let answered = admitted.to_json();

        if let Some(code) = answered.get("code").and_then(Json::as_str) {
            let stored = StoredRefusal::new(code, answered.get("detail"));
            if stored.is(&RefusalCode::RequestConflict) {
                return CallAnswer::Refused(CallRefusal::RequestConflict);
            }
            if stored.is(&RefusalCode::RequestRunning) {
                return CallAnswer::Refused(CallRefusal::RequestRunning);
            }
            if stored.is(&RefusalCode::TooLarge) {
                return CallAnswer::Refused(CallRefusal::TooLarge);
            }
            return match self.call.refusal(&stored) {
                Some(refusal) => CallAnswer::Refused(CallRefusal::Own(refusal)),
                None => CallAnswer::Refused(CallRefusal::Unexpected(stored)),
            };
        }

        let receipt = answered.get("detail").and_then(|detail| detail.get("receipt"));
        match receipt.and_then(C::Receipt::decode) {
            Some(receipt) => CallAnswer::Done(receipt),
            None => CallAnswer::Unread(UnreadAnswer::new(&answered)),
        }
    }
}

impl<'c, T, C: BuiltCall> CallAdmits<T> for BuiltAdmits<'c, C> {
    type Builder = BuiltAdmit<'c, C>;

    fn first(&self) -> BuiltAdmit<'c, C> {
        BuiltAdmit::Opening {
            codec: self.codec,
            call: self.call,
        }
    }

    fn next(&self, results: &[Json]) -> Option<BuiltAdmit<'c, C>> {
        let opening = results.first()?.get("detail")?.get("receipt")?;
        let receipt = C::Receipt::decode(opening)?;
        let stages = self.call.stages(&receipt);

        let written: Vec<(C::Stage, bool)> = results
            .iter()
            .skip(1)
            .filter_map(|result| {
                let detail = result.get("detail")?;
                let stage = C::Stage::decode(detail.get("stage")?)?;
                Some((stage, detail.get("more")?.as_bool()?))
            })
            .collect();
        let stage = match written.last() {
            Some((stage, true)) => stage.clone(),
            Some((_, false)) | None => {
                let finished =
                    |stage: &C::Stage| written.iter().any(|(done, more)| !more && done == stage);
                stages.iter().find(|stage| !finished(stage))?.clone()
            }
        };

        let last = stages.last() == Some(&stage);
        Some(BuiltAdmit::Stage {
            codec: self.codec,
            call: self.call,
            scope: self.call.stage_scope(self.codec, &stage),
            stage,
            receipt: last.then_some(receipt),
        })
    }
}

// One admit of a built call: the opening, or a stage's, the last carrying the receipt the call answers.
pub enum BuiltAdmit<'c, C: BuiltCall> {
    Opening {
        codec: &'c RecordCodec,
        call: &'c C,
    },
    Stage {
        codec: &'c RecordCodec,
        call: &'c C,
        scope: ScopeRef,
        stage: C::Stage,
        receipt: Option<C::Receipt>,
    },
}

impl<T, C: BuiltCall> IntentBuilder<T> for BuiltAdmit<'_, C> {
    fn initial(&self) -> Initial<'_> {
        match self {
            Self::Opening { call, .. } => Initial::Scope {
                scope: call.scope(),
                trees: call.trees(),
            },
            Self::Stage { scope, .. } => Initial::Scope { scope, trees: &[] },
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        match self {
            Self::Opening { codec, call } => {
                let opened = call.open(codec, locked).await?;

                let receipt = BTreeMap::from([(Box::from("receipt"), opened.receipt().to_json())]);
                let detail = Json::Object(Object::new(receipt));
                let deltas: Vec<Json> = opened.deltas().iter().map(ServerDelta::to_json).collect();
                if deltas.is_empty() {
                    return Ok(Built::Nothing {
                        detail: Some(detail),
                    });
                }
                Ok(Built::Deltas(BuiltDeltas::new(deltas).with_detail(detail)))
            }
            Self::Stage {
                codec,
                call,
                stage,
                receipt,
                ..
            } => {
                let missing = call.missing(codec, stage, locked).await?;

                let mut intent = Vec::new();
                let mut bytes = 0;
                let mut more = false;
                for delta in &missing {
                    let delta = delta.to_json();
                    let size = Canonical::new(&delta).as_str().len();
                    if !intent.is_empty() && bytes + size > PUSH_MAX_BYTES.get() {
                        more = true;
                        break;
                    }
                    bytes += size;
                    intent.push(delta);
                }

                let mut detail = BTreeMap::from([
                    (Box::from("stage"), stage.to_json()),
                    (Box::from("more"), Json::Bool(more)),
                ]);
                if let Some(receipt) = receipt.as_ref().filter(|_| !more) {
                    detail.insert(Box::from("receipt"), receipt.to_json());
                }
                let detail = Json::Object(Object::new(detail));
                if intent.is_empty() {
                    return Ok(Built::Nothing {
                        detail: Some(detail),
                    });
                }
                Ok(Built::Deltas(BuiltDeltas::new(intent).with_detail(detail)))
            }
        }
    }
}

// The deltas whose record the locked scope holds in no state; a foreign id is written, for the engine to refuse.
pub async fn absent<T, L: Locked<T>>(
    locked: &mut L,
    wanted: &[ServerDelta],
) -> Result<Vec<ServerDelta>, RuleError> {
    let own = locked.own_scope();

    let mut missing = Vec::new();
    for same_type in wanted.chunk_by(|one, next| one.type_decl().id() == next.type_decl().id()) {
        let ids: Vec<_> = same_type.iter().map(|delta| delta.id().clone()).collect();
        let states = locked.find_id_states(&own, same_type[0].type_decl(), &ids).await?;

        for delta in same_type {
            match states.get(delta.id()) {
                None | Some(IdState::None | IdState::Foreign) => missing.push(delta.clone()),
                Some(IdState::Alive { .. } | IdState::Dead { .. }) => {}
            }
        }
    }
    Ok(missing)
}
