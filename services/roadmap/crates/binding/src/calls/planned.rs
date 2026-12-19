use std::collections::{BTreeMap, BTreeSet};
use std::iter;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use domain::ids::{TreeId, TreeSeq};
use domain::intent::Writes;
use domain::records::Life;
use sync_core::clock::EpochMs;
use sync_core::id::{ScopeKey, ScopePlace, ScopeRef, TreeId as ScopeTree};
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::seq::Seq;
use sync_server::admission::result::Admitted;
use sync_server::errors::{CallError, RuleError, StoreFault, TransientCause};
use sync_server::ports::call::{Built, BuiltDeltas, CallAdmits, Initial, IntentBuilder};
use sync_server::ports::product::{Locked, ServerDelta};
use sync_server::ports::store::{ReadTransaction, ScopeHead};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::calls::built::CallAnswer;
use crate::codec::RecordCodec;
use crate::errors::{CallRefusal, StoredRefusal};

// A call whose admits one plan fixed; without a request, a failure between two answers that the first may stand.
pub trait PlannedCall: Send + Sync {
    fn tool(&self) -> &'static str;

    fn args(&self) -> &Json;

    fn plan(&self) -> &CallPlan;
}

// The heads a plan's read found, by scope it asked; one absent or dead stands at zero, as one its admission creates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadHeads {
    seqs: BTreeMap<ScopeKey, Seq>,
}

impl ReadHeads {
    pub async fn find<R: ReadTransaction>(
        read: &mut R,
        scopes: &[ScopeKey],
    ) -> Result<ReadHeads, StoreFault> {
        let found = read.find_scopes(scopes).await?;
        let alive: BTreeMap<&ScopeKey, Seq> = found
            .iter()
            .filter(|head| head.is_alive())
            .map(|head| (head.key(), head.seq()))
            .collect();

        let seqs = scopes.iter().map(|scope| {
            let seq = alive.get(scope).copied().unwrap_or(Seq::ZERO);
            (scope.clone(), seq)
        });
        Ok(ReadHeads {
            seqs: seqs.collect(),
        })
    }

    // The head the read found the scope at; none where it never asked, which no admit may pin.
    pub fn seq(&self, scope: &ScopeKey) -> Option<Seq> {
        self.seqs.get(scope).copied()
    }

    pub fn scopes(&self) -> Vec<&ScopeKey> {
        self.seqs.keys().collect()
    }

    // Whether the scope stands, as an admit locked it, where the read found it; dead or absent alike at zero.
    pub fn holds(&self, scope: &ScopeKey, locked: Option<&ScopeHead>) -> bool {
        let Some(read) = self.seq(scope) else {
            unreachable!("an admit pins only a scope its plan read: {scope}");
        };
        let alive = locked.filter(|head| head.is_alive());

        alive.map_or(Seq::ZERO, ScopeHead::seq) == read
    }

    pub fn to_json(&self) -> Json {
        let heads = self.seqs.iter().fold(ObjectBuilder::new(), |heads, (scope, seq)| {
            heads.count(scope.as_str(), seq.get())
        });
        heads.object()
    }

    pub fn decode(kept: &Json) -> Option<ReadHeads> {
        let mut seqs = BTreeMap::new();
        for (scope, seq) in kept.as_object()?.members() {
            seqs.insert(ScopeKey::parse(scope).ok()?, Seq::parse(seq)?);
        }

        Some(ReadHeads { seqs })
    }
}

// One admit a plan fixed: the scope it writes, the trees it names, the caller's own scopes it pins, and its deltas.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedAdmit {
    scope: ScopeRef,
    trees: Vec<ScopeTree>,
    own: Vec<ScopeKey>,
    deltas: Vec<Json>,
}

impl PlannedAdmit {
    const SCOPE: &str = "scope";
    const TREES: &str = "trees";
    const OWN: &str = "own";
    const DELTAS: &str = "d";

    pub fn new(scope: ScopeRef, trees: Vec<ScopeTree>, deltas: Vec<Json>) -> Self {
        let trees: BTreeSet<ScopeTree> = trees.into_iter().collect();

        Self {
            scope,
            trees: trees.into_iter().collect(),
            own: Vec::new(),
            deltas,
        }
    }

    // A plan's writes as admits in landing order: the account, each tree, each overlay naming the trees it opens.
    pub fn all(codec: &RecordCodec, writes: &Writes) -> Vec<PlannedAdmit> {
        let to_json = |deltas: Vec<ServerDelta>| deltas.iter().map(ServerDelta::to_json).collect();

        let Ok(account_scope) = ScopeRef::new("self/roadmap") else {
            unreachable!("the caller's roadmap scope is a scope reference");
        };
        let account = Some(writes.account()).filter(|account| !account.is_empty());
        let account = account.map(|account| {
            let deltas = codec.account_write_deltas(account);
            PlannedAdmit::new(account_scope, Vec::new(), to_json(deltas))
        });

        let roadmaps = writes.roadmaps().iter().map(|(&tree, roadmap)| {
            let meta = roadmap.meta().map(|meta| codec.meta_write_delta(meta));
            let contents = codec.roadmap_write_deltas(roadmap);
            let deltas = meta.into_iter().chain(contents).collect();
            PlannedAdmit::new(
                ScopeRef::Tree(codec.scope_tree(tree)),
                Vec::new(),
                to_json(deltas),
            )
        });

        let overlays = writes.overlays().iter().map(|(&tree, overlay)| {
            let pointers = overlay.pointers().writes().into_iter().map(|write| write.record());
            let opened = pointers.filter(|pointer| pointer.present());
            let opened = opened.map(|pointer| codec.scope_tree(pointer.opens())).collect();
            let deltas = codec.overlay_write_deltas(overlay);
            PlannedAdmit::new(
                ScopeRef::Overlay(codec.scope_tree(tree)),
                opened,
                to_json(deltas),
            )
        });

        account.into_iter().chain(roadmaps).chain(overlays).collect()
    }

    // The same admit pinning every scope its plan read but its own: the trees it names, and the caller's own others.
    pub fn pinning(self, heads: &ReadHeads) -> Self {
        let mut trees = self.trees;
        let mut own = Vec::new();
        let others =
            heads.scopes().into_iter().filter(|scope| scope.place().reference() != self.scope);
        for scope in others {
            match scope.place() {
                ScopePlace::Tree(tree) => trees.push(tree),
                ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => own.push(scope.clone()),
            }
        }

        let named = PlannedAdmit::new(self.scope, trees, self.deltas);
        Self { own, ..named }
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn trees(&self) -> &[ScopeTree] {
        &self.trees
    }

    pub fn own(&self) -> &[ScopeKey] {
        &self.own
    }

    pub fn deltas(&self) -> &[Json] {
        &self.deltas
    }

    pub fn to_json(&self) -> Json {
        let text = |text: &str| Json::String(text.into());
        let trees = self.trees.iter().map(|tree| text(tree.as_str())).collect();
        let own = self.own.iter().map(|scope| text(scope.as_str())).collect();
        let admit = BTreeMap::from([
            (Box::from(Self::SCOPE), text(&self.scope.to_string())),
            (Box::from(Self::TREES), Json::Array(trees)),
            (Box::from(Self::OWN), Json::Array(own)),
            (
                Box::from(Self::DELTAS),
                Json::Array(self.deltas.clone().into_boxed_slice()),
            ),
        ]);
        Json::Object(Object::new(admit))
    }

    pub fn decode(kept: &Json) -> Option<PlannedAdmit> {
        let scope = ScopeRef::new(kept.get(Self::SCOPE)?.as_str()?).ok()?;
        let mut trees = Vec::new();
        for tree in kept.get(Self::TREES)?.as_array()? {
            trees.push(ScopeTree::new(tree.as_str()?).ok()?);
        }
        let mut own = Vec::new();
        for scope in kept.get(Self::OWN)?.as_array()? {
            own.push(ScopeKey::parse(scope.as_str()?).ok()?);
        }
        let deltas = kept.get(Self::DELTAS)?.as_array()?.to_vec();

        let decoded = PlannedAdmit::new(scope, trees, deltas);
        Some(Self { own, ..decoded })
    }
}

// A plan's call: admits whose first pins its read heads and keeps the rest, or a refusal whose admit declines.
#[derive(Clone, Debug, PartialEq)]
pub enum CallPlan {
    Admits {
        heads: ReadHeads,
        first: PlannedAdmit,
        kept: Vec<PlannedAdmit>,
        reply: String,
    },
    Declined {
        admit: PlannedAdmit,
    },
}

impl CallPlan {
    pub const REPLY: &str = "reply";
    pub const KEPT: &str = "kept";
    pub const HEADS: &str = "heads";
    pub const GONE: &str = "tree";

    // The seq the edited tree stands at once a plan's call lands: one past the head it read where the plan writes it.
    pub fn landing_seq(tree: TreeId, read_at: TreeSeq, writes: &Writes) -> TreeSeq {
        let writes_tree = writes.roadmap(tree).is_some_and(|roadmap| !roadmap.is_empty());

        match writes_tree {
            true => TreeSeq::new(read_at.value() + 1),
            false => read_at,
        }
    }

    // How many of the plan's admits write rows: what a send that failed may have written, whole or in part.
    pub fn writing_admits(&self) -> usize {
        match self {
            CallPlan::Admits { first, kept, .. } => {
                let admits = iter::once(first).chain(kept);
                admits.filter(|admit| !admit.deltas().is_empty()).count()
            }
            CallPlan::Declined { .. } => 0,
        }
    }
}

// How far one send's admits got: how many landed, and whether the first declined, which the engine cannot tell.
#[derive(Debug, Default)]
pub struct CallProgress {
    landed: AtomicUsize,
    declined: AtomicBool,
}

impl CallProgress {
    pub fn new() -> Self {
        Self::default()
    }

    // The first admit's decline, unstored, so the plan is made again on what stands now.
    pub fn decline(&self, scope: ScopeKey) -> RuleError {
        self.declined.store(true, Ordering::SeqCst);

        let scopes = vec![scope];
        RuleError::Store(StoreFault::Transient(TransientCause::Moved { scopes }))
    }
}

// How many admits landed before the one refused: as this send counted, or unknown, its request's answer replayed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandedAdmits {
    Counted(usize),
    Replayed,
}

// A planned call's refusal as its admit stored it, and how many of its admits landed before the one refused.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedRefusal {
    stored: StoredRefusal,
    landed: LandedAdmits,
}

impl PlannedRefusal {
    pub fn new(stored: StoredRefusal, landed: LandedAdmits) -> Self {
        Self { stored, landed }
    }

    pub fn stored(&self) -> &StoredRefusal {
        &self.stored
    }

    pub fn landed(&self) -> LandedAdmits {
        self.landed
    }
}

// Why a planned call answered nothing: its first admit declined, so its plan is made again, or the engine failed.
#[derive(Debug)]
pub enum PlannedFailure {
    Declined,
    Call(CallError),
}

// The library's admits of a planned call: its first, then those the first kept, whichever send's plan made them.
pub struct PlannedAdmits<'c, C> {
    call: &'c C,
    progress: &'c CallProgress,
}

impl<'c, C: PlannedCall> PlannedAdmits<'c, C> {
    pub fn new(call: &'c C, progress: &'c CallProgress) -> Self {
        Self { call, progress }
    }

    // What the engine said of the call, fresh or stored: its reply, why an admit was refused, or why it failed.
    pub fn answer(
        &self,
        called: Result<Admitted, CallError>,
    ) -> Result<CallAnswer<String, PlannedRefusal>, PlannedFailure> {
        let admitted = match called {
            Ok(admitted) => admitted,
            Err(_) if self.progress.declined.load(Ordering::SeqCst) => {
                return Err(PlannedFailure::Declined);
            }
            Err(error) => return Err(PlannedFailure::Call(error)),
        };
        let answered = admitted.to_json();

        if let Some(code) = answered.get("code").and_then(Json::as_str) {
            let stored = StoredRefusal::new(code, answered.get("detail"));
            if stored.is(&RefusalCode::RequestConflict) {
                return Ok(CallAnswer::Refused(CallRefusal::RequestConflict));
            }
            if stored.is(&RefusalCode::RequestRunning) {
                return Ok(CallAnswer::Refused(CallRefusal::RequestRunning));
            }

            let landed = match (&admitted, self.progress.landed.load(Ordering::SeqCst)) {
                (Admitted::Stored(_), 0) => LandedAdmits::Replayed,
                (Admitted::Stored(_) | Admitted::Answered(_), landed) => {
                    LandedAdmits::Counted(landed)
                }
            };
            let refused = PlannedRefusal::new(stored, landed);
            return Ok(CallAnswer::Refused(CallRefusal::Own(refused)));
        }

        let reply = answered.get("detail").and_then(|detail| detail.get(CallPlan::REPLY));
        match reply.and_then(Json::as_str) {
            Some(reply) => Ok(CallAnswer::Done(reply.to_owned())),
            None => Ok(CallAnswer::Undecoded { code: None }),
        }
    }
}

impl<'c, T, C: PlannedCall> CallAdmits<T> for PlannedAdmits<'c, C> {
    type Builder = PlannedBuilder<'c>;

    fn first(&self) -> PlannedBuilder<'c> {
        match self.call.plan() {
            CallPlan::Admits {
                heads,
                first,
                kept,
                reply,
            } => PlannedBuilder::Pinned {
                admit: first,
                heads,
                kept,
                reply,
                progress: self.progress,
            },
            CallPlan::Declined { admit } => PlannedBuilder::Declining {
                admit,
                progress: self.progress,
            },
        }
    }

    fn next(&self, results: &[Json]) -> Option<PlannedBuilder<'c>> {
        self.progress.landed.store(results.len(), Ordering::SeqCst);

        let detail = results.first()?.get("detail")?;
        let kept = detail.get(CallPlan::KEPT)?.as_array()?;
        let admit = PlannedAdmit::decode(kept.get(results.len() - 1)?)?;
        let heads = ReadHeads::decode(detail.get(CallPlan::HEADS)?)?;
        let reply = detail.get(CallPlan::REPLY)?.clone();

        Some(PlannedBuilder::Kept {
            admit,
            heads,
            reply,
        })
    }
}

// One admit of a planned call: the first, a refused plan's declining one, or one the first kept; each pins its scope.
pub enum PlannedBuilder<'c> {
    Pinned {
        admit: &'c PlannedAdmit,
        heads: &'c ReadHeads,
        kept: &'c [PlannedAdmit],
        reply: &'c str,
        progress: &'c CallProgress,
    },
    Declining {
        admit: &'c PlannedAdmit,
        progress: &'c CallProgress,
    },
    Kept {
        admit: PlannedAdmit,
        heads: ReadHeads,
        reply: Json,
    },
}

impl<T> IntentBuilder<T> for PlannedBuilder<'_> {
    fn initial(&self) -> Initial<'_> {
        let admit = match self {
            Self::Pinned { admit, .. } | Self::Declining { admit, .. } => *admit,
            Self::Kept { admit, .. } => admit,
        };

        Initial::Scope {
            scope: admit.scope(),
            trees: admit.trees(),
            own: admit.own(),
        }
    }

    // The first declines, unstored, on a moved head or gone tree; a kept one refuses, stored, as the first landed.
    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        let (admit, detail) = match self {
            Self::Declining { progress, .. } => {
                return Err(progress.decline(locked.own_scope().key().clone()));
            }
            Self::Pinned {
                admit,
                heads,
                kept,
                reply,
                progress,
            } => {
                let own = locked.own_scope();
                if !heads.holds(own.key(), locked.head(&own)) {
                    return Err(progress.decline(own.key().clone()));
                }

                for scope in admit.own() {
                    let scope = locked.declared(scope)?;
                    if !heads.holds(scope.key(), locked.head(&scope)) {
                        return Err(progress.decline(scope.key().clone()));
                    }
                }

                for tree in admit.trees() {
                    let scope = match locked.readable(tree) {
                        Ok(scope) => scope,
                        Err(RuleError::Refused(_)) => {
                            return Err(progress.decline(ScopeKey::tree(tree)));
                        }
                        Err(other) => return Err(other),
                    };
                    if !heads.holds(scope.key(), locked.head(&scope)) {
                        return Err(progress.decline(scope.key().clone()));
                    }
                }

                let kept = kept.iter().map(PlannedAdmit::to_json).collect();
                let detail = BTreeMap::from([
                    (Box::from(CallPlan::REPLY), Json::String((*reply).into())),
                    (Box::from(CallPlan::KEPT), Json::Array(kept)),
                    (Box::from(CallPlan::HEADS), heads.to_json()),
                ]);
                (*admit, detail)
            }
            Self::Kept {
                admit,
                heads,
                reply,
            } => {
                for tree in admit.trees() {
                    match locked.readable(tree) {
                        Ok(_) => {}
                        Err(RuleError::Refused(_)) => {
                            let gone = BTreeMap::from([(
                                Box::from(CallPlan::GONE),
                                Json::String(tree.as_str().into()),
                            )]);
                            let stale = Refusal::new(RefusalCode::Stale)
                                .with_detail(Json::Object(Object::new(gone)));
                            return Err(RuleError::Refused(stale));
                        }
                        Err(other) => return Err(other),
                    }
                }

                let own = locked.own_scope();
                if !heads.holds(own.key(), locked.head(&own)) {
                    return Err(RuleError::Refused(Refusal::new(RefusalCode::Stale)));
                }

                for scope in admit.own() {
                    let scope = locked.declared(scope)?;
                    if !heads.holds(scope.key(), locked.head(&scope)) {
                        return Err(RuleError::Refused(Refusal::new(RefusalCode::Stale)));
                    }
                }

                let detail = BTreeMap::from([(Box::from(CallPlan::REPLY), reply.clone())]);
                (admit, detail)
            }
        };

        let detail = Json::Object(Object::new(detail));
        if admit.deltas().is_empty() {
            return Ok(Built::Nothing {
                detail: Some(detail),
            });
        }
        Ok(Built::Deltas(
            BuiltDeltas::new(admit.deltas().to_vec()).with_detail(detail),
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sync_server::admission::result::IntentResult;
    use sync_server::errors::AdapterReport;

    use crate::binding::RoadmapBinding;
    use crate::calls::edit::{EditCall, EditedTree};

    use super::*;

    #[test]
    fn a_send_answers_its_decline_apart_from_a_failure_and_a_replayed_refusal_as_uncounted() {
        let binding = RoadmapBinding::new().unwrap();
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let edited = EditedTree::new(tree, true, BTreeSet::new());
        let call = EditCall::declined(binding.codec(), "update_nodes", "{}", &edited);
        let lost = || {
            let report = AdapterReport::new("postgres", "connection lost");
            Err(CallError::Transient(StoreFault::Transient(
                TransientCause::Connection(report),
            )))
        };
        let too_large = IntentResult::Refused(Refusal::new(RefusalCode::TooLarge));

        let declining = CallProgress::new();
        let _declined = declining.decline(ScopeKey::tree(&binding.codec().scope_tree(tree)));
        let declined = PlannedAdmits::new(&call, &declining).answer(lost());

        let progress = CallProgress::new();
        let admits = PlannedAdmits::new(&call, &progress);
        let failed = admits.answer(lost());
        let refused = admits.answer(Ok(Admitted::Answered(too_large.clone())));
        let replayed = admits.answer(Ok(Admitted::Stored(too_large.to_json())));

        let answers = [declined, failed, refused, replayed].map(|answer| match answer {
            Ok(CallAnswer::Refused(CallRefusal::Own(refused))) => {
                format!("{} after {:?}", refused.stored().code(), refused.landed())
            }
            Ok(other) => format!("{other:?}"),
            Err(PlannedFailure::Declined) => "declined".to_owned(),
            Err(PlannedFailure::Call(error)) => format!("failed: {error}"),
        });
        assert_eq!(
            answers,
            [
                "declined",
                "failed: an admit of the call failed, and those before it stand: transient connection failure \
                 (postgres: connection lost)",
                "too-large after Counted(0)",
                "too-large after Replayed",
            ]
        );
    }
}
