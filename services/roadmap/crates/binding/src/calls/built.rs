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
use crate::errors::{CallRefusal, StoredRefusal};

// A server-origin call of several admits: an opening that judges and plants, then its stages.
pub trait BuiltCall: Send + Sync {
    type Receipt: CallPart;
    type Stage: CallPart + PartialEq;
    type Refusal: Send + 'static;

    fn tool(&self) -> &'static str;

    fn args(&self) -> Json;

    fn scope(&self) -> &ScopeRef;

    fn trees(&self) -> &[ScopeTree];

    // The opening admit under its lock: a refusal here is made before anything is written.
    fn open<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        locked: &mut L,
    ) -> impl Future<Output = Result<Opened<Self::Receipt>, RuleError>> + Send;

    // The receipt the opening's answer holds: the one its detail stored, or what its command answered.
    fn opened(&self, answer: &Json) -> Option<Self::Receipt>;

    // The stages after the opening that stored `receipt`, by those its parts `finished`: a resend takes the first left.
    fn stages(&self, receipt: &Self::Receipt, finished: &[Self::Stage]) -> Vec<Self::Stage>;

    fn stage_scope(&self, codec: &RecordCodec, stage: &Self::Stage) -> ScopeRef;

    // What the stage's scope lacks under its lock, planned against the stored receipt: none ends the stage.
    fn missing<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        receipt: &Self::Receipt,
        stage: &Self::Stage,
        locked: &mut L,
    ) -> impl Future<Output = Result<Vec<ServerDelta>, RuleError>> + Send;

    // The call's own refusal as a part stored it, or none where the stored refusal is not one it makes.
    fn refusal(&self, stored: &StoredRefusal) -> Option<Self::Refusal>;
}

// A value a call's stored parts carry, and read back on a resend.
pub trait CallPart: Sized + Clone + Send + Sync {
    fn to_json(&self) -> Json;

    fn decode(part: &Json) -> Option<Self>;
}

// The stage of a call whose opening admits all of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoStage {}

impl CallPart for NoStage {
    fn to_json(&self) -> Json {
        match *self {}
    }

    fn decode(_part: &Json) -> Option<Self> {
        None
    }
}

// What the opening admits: deltas it planted with the receipt they store, or one command, whose answer is its receipt.
pub enum Opened<R> {
    Planted {
        deltas: Vec<ServerDelta>,
        receipt: R,
    },
    Commanded {
        intent: Json,
    },
}

// What a call answered: its receipt, a refusal, or an answer no call of its kind gives, named by its code alone.
#[derive(Clone, Debug, PartialEq)]
pub enum CallAnswer<R, F> {
    Done(R),
    Refused(CallRefusal<F>),
    Undecoded { code: Option<Box<str>> },
}

// The library's admits of a `BuiltCall`: every part stores the receipt and the stage it wrote, so a resend goes on.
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
                None => CallAnswer::Undecoded {
                    code: Some(Box::from(code)),
                },
            };
        }

        // A stage's answer carries the receipt in its detail; the opening's is read as the call reads it.
        let detail = answered.get("detail");
        let receipt = match detail.and_then(|detail| detail.get("stage")) {
            Some(_) => detail.and_then(|detail| detail.get("receipt")).and_then(C::Receipt::decode),
            None => self.call.opened(&answered),
        };
        match receipt {
            Some(receipt) => CallAnswer::Done(receipt),
            None => CallAnswer::Undecoded { code: None },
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
        let receipt = self.call.opened(results.first()?)?;

        let finished: Vec<C::Stage> = results
            .iter()
            .skip(1)
            .filter_map(|result| result.get("detail"))
            .filter(|detail| detail.get("more") == Some(&Json::Bool(false)))
            .filter_map(|detail| C::Stage::decode(detail.get("stage")?))
            .collect();
        let stages = self.call.stages(&receipt, &finished);
        let stage = stages.into_iter().find(|stage| !finished.contains(stage))?;

        Some(BuiltAdmit::Stage {
            codec: self.codec,
            call: self.call,
            scope: self.call.stage_scope(self.codec, &stage),
            stage,
            receipt,
        })
    }
}

// One admit of a built call: the opening, or a stage's, each carrying the receipt the call answers whichever ends it.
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
        receipt: C::Receipt,
    },
}

impl<T, C: BuiltCall> IntentBuilder<T> for BuiltAdmit<'_, C> {
    fn initial(&self) -> Initial<'_> {
        match self {
            Self::Opening { call, .. } => Initial::Scope {
                scope: call.scope(),
                trees: call.trees(),
                own: &[],
            },
            Self::Stage { scope, .. } => Initial::Scope {
                scope,
                trees: &[],
                own: &[],
            },
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        match self {
            Self::Opening { codec, call } => {
                let (deltas, receipt) = match call.open(codec, locked).await? {
                    Opened::Planted { deltas, receipt } => (deltas, receipt),
                    Opened::Commanded { intent } => return Ok(Built::Intent(intent)),
                };

                let receipt = BTreeMap::from([(Box::from("receipt"), receipt.to_json())]);
                let detail = Json::Object(Object::new(receipt));
                let deltas: Vec<Json> = deltas.iter().map(ServerDelta::to_json).collect();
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
                let missing = call.missing(codec, receipt, stage, locked).await?;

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

                let detail = BTreeMap::from([
                    (Box::from("stage"), stage.to_json()),
                    (Box::from("more"), Json::Bool(more)),
                    (Box::from("receipt"), receipt.to_json()),
                ]);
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
