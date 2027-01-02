use std::collections::{BTreeMap, BTreeSet};
use std::iter;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use product_roadmap::ids::{TreeId, TreeSeq};
use product_roadmap::intent::{MetaRegister, Writes};
use product_roadmap::records::Life;
use product_roadmap::values::AgentName;
use sync_core::clock::EpochMs;
use sync_core::codes::RefusalCode;
use sync_core::id::{ScopeKey, ScopePlace, ScopeRef, TreeId as ScopeTree};
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::seq::Seq;
use sync_server::admission::result::Admitted;
use sync_server::errors::{CallError, RuleError, StoreFault, TransientCause};
use sync_server::ports::call::{Built, BuiltDeltas, CallAdmits, Initial, IntentBuilder};
use sync_server::ports::product::{CallNote, Locked, ServerDelta};
use sync_server::ports::store::{ReadTransaction, ScopeHead};
use sync_server::refusal::Refusal;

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
    pub fn new(seqs: BTreeMap<ScopeKey, Seq>) -> Self {
        Self { seqs }
    }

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
        Ok(ReadHeads::new(seqs.collect()))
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

        Some(ReadHeads::new(seqs))
    }
}

// One admit a plan fixed: the scope it writes, the trees it names, his own scopes it pins as the first, and its deltas.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedAdmit {
    scope: ScopeRef,
    trees: Vec<ScopeTree>,
    own: Vec<ScopeRef>,
    deltas: Vec<Json>,
}

impl PlannedAdmit {
    const SCOPE: &str = "scope";
    const TREES: &str = "trees";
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

    // An admit of the caller's own account that writes nothing: it stands whatever became of any tree.
    pub fn writeless() -> PlannedAdmit {
        let Ok(account) = ScopeRef::new("self/roadmap") else {
            unreachable!("the caller's roadmap scope is a scope reference");
        };

        PlannedAdmit::new(account, Vec::new(), Vec::new())
    }

    // The same admit pinning every scope its plan read but its own and those `written` by admits that pin them.
    pub fn pinning(self, heads: &ReadHeads, written: &[&ScopeRef]) -> Self {
        let mut trees = self.trees;
        let mut own = Vec::new();
        // A plan reads trees and its caller's own scopes alone, so a scope's reference names it among them.
        let others = heads.scopes().into_iter().filter(|scope| {
            let reference = scope.place().reference();
            reference != self.scope && !written.contains(&&reference)
        });
        for scope in others {
            match scope.place() {
                ScopePlace::Tree(tree) => trees.push(tree),
                ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => {
                    own.push(scope.place().reference());
                }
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

    pub fn own(&self) -> &[ScopeRef] {
        &self.own
    }

    pub fn deltas(&self) -> &[Json] {
        &self.deltas
    }

    // What the admit writes, as its deltas say: its scope, and the meta registers it sets there.
    pub fn part(&self, codec: &RecordCodec) -> AdmitPart {
        let meta = self.deltas.iter().flat_map(|delta| codec.written_meta(delta)).collect();
        AdmitPart::new(AdmitScope::new(&self.scope), meta)
    }

    pub fn to_json(&self) -> Json {
        let text = |text: &str| Json::String(text.into());
        let trees = self.trees.iter().map(|tree| text(tree.as_str())).collect();
        let admit = BTreeMap::from([
            (Box::from(Self::SCOPE), text(&self.scope.to_string())),
            (Box::from(Self::TREES), Json::Array(trees)),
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
        let deltas = kept.get(Self::DELTAS)?.as_array()?.to_vec();

        Some(PlannedAdmit::new(scope, trees, deltas))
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
    pub const FIRST: &str = "first";
    pub const KEPT: &str = "kept";
    pub const HEADS: &str = "heads";
    pub const GONE: &str = "tree";

    // A refused plan's: its admit declines, unstored, so only a reply its request stored before answers the call.
    pub fn declined() -> CallPlan {
        CallPlan::Declined {
            admit: PlannedAdmit::writeless(),
        }
    }

    // The seq the edited tree stands at once a plan's call lands: one past the head it read where the plan writes it.
    pub fn landing_seq(tree: TreeId, read_at: TreeSeq, writes: &Writes) -> TreeSeq {
        let writes_tree = writes.roadmap(tree).is_some_and(|roadmap| !roadmap.is_empty());

        match writes_tree {
            true => TreeSeq::new(read_at.value() + 1),
            false => read_at,
        }
    }

    // What the plan's admits write, in landing order: what a send that failed may have written.
    pub fn writing_parts(&self, codec: &RecordCodec) -> Vec<AdmitPart> {
        match self {
            CallPlan::Admits { first, kept, .. } => {
                let admits = iter::once(first).chain(kept);
                let writing = admits.filter(|admit| !admit.deltas().is_empty());
                writing.map(|admit| admit.part(codec)).collect()
            }
            CallPlan::Declined { .. } => Vec::new(),
        }
    }
}

// The scope one admit of a call writes, as the domain names it: the caller's account, a tree, or his overlay of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdmitScope {
    Account,
    Tree(TreeId),
    Overlay(TreeId),
}

impl AdmitScope {
    pub fn new(scope: &ScopeRef) -> AdmitScope {
        let domain_tree = |tree: &ScopeTree| {
            let Ok(tree) = TreeId::new(tree.as_str()) else {
                unreachable!("the registry's tree id pattern is the domain's");
            };
            tree
        };

        match scope {
            ScopeRef::Product(_) => AdmitScope::Account,
            ScopeRef::Tree(tree) => AdmitScope::Tree(domain_tree(tree)),
            ScopeRef::Overlay(tree) => AdmitScope::Overlay(domain_tree(tree)),
            ScopeRef::Device(_) => unreachable!("a roadmap call admits no device scope"),
        }
    }

    pub fn reference(self, codec: &RecordCodec) -> ScopeRef {
        match self {
            AdmitScope::Account => {
                let Ok(account) = ScopeRef::new("self/roadmap") else {
                    unreachable!("the caller's roadmap scope is a scope reference");
                };
                account
            }
            AdmitScope::Tree(tree) => ScopeRef::Tree(codec.scope_tree(tree)),
            AdmitScope::Overlay(tree) => ScopeRef::Overlay(codec.scope_tree(tree)),
        }
    }
}

// What one admit of a call writes, as the domain names it: its scope, and the registers of a tree's meta it sets there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdmitPart {
    scope: AdmitScope,
    meta: BTreeSet<MetaRegister>,
}

impl AdmitPart {
    const SCOPE: &str = "scope";
    const META: &str = "meta";

    pub fn new(scope: AdmitScope, meta: BTreeSet<MetaRegister>) -> Self {
        Self { scope, meta }
    }

    pub fn scope(&self) -> AdmitScope {
        self.scope
    }

    pub fn meta(&self) -> &BTreeSet<MetaRegister> {
        &self.meta
    }

    pub fn to_json(&self, codec: &RecordCodec) -> Json {
        let text = |text: &str| Json::String(text.into());
        let meta = self.meta.iter().map(|&register| text(codec.meta_field(register))).collect();
        let part = BTreeMap::from([
            (
                Box::from(Self::SCOPE),
                text(&self.scope.reference(codec).to_string()),
            ),
            (Box::from(Self::META), Json::Array(meta)),
        ]);
        Json::Object(Object::new(part))
    }

    pub fn decode(codec: &RecordCodec, stored: &Json) -> Option<AdmitPart> {
        let scope = ScopeRef::new(stored.get(Self::SCOPE)?.as_str()?).ok()?;
        let fields = stored.get(Self::META)?.as_array()?.iter();
        let meta =
            fields.map(|field| codec.meta_register(field.as_str()?)).collect::<Option<_>>()?;

        Some(AdmitPart::new(AdmitScope::new(&scope), meta))
    }
}

// How far one send's admits got: how many landed, what each admit it ran writes, and whether the first declined.
#[derive(Debug, Default)]
pub struct CallProgress {
    landed: AtomicUsize,
    writing: OnceLock<Vec<Option<AdmitPart>>>,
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
        RuleError::Store(StoreFault::Transient(TransientCause::Declined { scopes }))
    }
}

// What a refused call wrote: the parts its admits landed and did not, as this send counted, or unknown, replayed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LandedAdmits {
    Counted {
        written: Vec<AdmitPart>,
        unwritten: Vec<AdmitPart>,
    },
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

    pub fn landed(&self) -> &LandedAdmits {
        &self.landed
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
    codec: &'c RecordCodec,
    call: &'c C,
    progress: &'c CallProgress,
    note: Option<CallNote>,
}

impl<'c, C: PlannedCall> PlannedAdmits<'c, C> {
    pub fn new(
        codec: &'c RecordCodec,
        call: &'c C,
        progress: &'c CallProgress,
        agent: Option<&AgentName>,
    ) -> Self {
        Self {
            codec,
            call,
            progress,
            note: agent.map(|agent| codec.call_note(agent)),
        }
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
                    let writing = self.progress.writing.get().map_or(&[][..], Vec::as_slice);
                    let (written, unwritten) = writing.split_at(landed.min(writing.len()));
                    LandedAdmits::Counted {
                        written: written.iter().flatten().cloned().collect(),
                        unwritten: unwritten.iter().flatten().cloned().collect(),
                    }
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

    fn note(&self) -> Option<&CallNote> {
        self.note.as_ref()
    }

    fn first(&self) -> PlannedBuilder<'c> {
        match self.call.plan() {
            CallPlan::Admits {
                heads,
                first,
                kept,
                reply,
            } => PlannedBuilder::Pinned {
                codec: self.codec,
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
        // The admits the first send planned, whichever send runs them: the first's stored part, then those it kept.
        self.progress.writing.get_or_init(|| {
            let first = detail.get(CallPlan::FIRST);
            let first = first.and_then(|part| AdmitPart::decode(self.codec, part));
            let kept = kept.iter().map(|admit| {
                let admit = PlannedAdmit::decode(admit)?;
                (!admit.deltas().is_empty()).then(|| admit.part(self.codec))
            });
            iter::once(first).chain(kept).collect()
        });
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
        codec: &'c RecordCodec,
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
                codec,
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

                for own in admit.own() {
                    let scope = locked.named_own(own)?;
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
                let mut detail = BTreeMap::from([
                    (Box::from(CallPlan::REPLY), Json::String((*reply).into())),
                    (Box::from(CallPlan::KEPT), Json::Array(kept)),
                    (Box::from(CallPlan::HEADS), heads.to_json()),
                ]);
                if !admit.deltas().is_empty() {
                    let part = admit.part(codec).to_json(codec);
                    detail.insert(Box::from(CallPlan::FIRST), part);
                }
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
    use product_roadmap::intent::Write;
    use product_roadmap::records::Meta;
    use sync_core::id::AccountId;
    use sync_server::admission::result::IntentResult;
    use sync_server::errors::AdapterReport;

    use crate::binding::RoadmapBinding;
    use crate::calls::built::BuiltAdmits;
    use crate::calls::create_tree::{RoadmapCall, RoadmapOpening};
    use crate::calls::edit::EditCall;

    use super::*;

    #[test]
    fn a_planned_and_a_built_call_tell_the_projection_the_agent_they_were_made_by() {
        let binding = RoadmapBinding::new().unwrap();
        let codec = binding.codec();
        let laptop = Some(AgentName::new("Big laptop"));
        let progress = CallProgress::new();
        let edit = EditCall::declined("update_nodes", "{}");
        let owner = AccountId::new("John Doe").unwrap();
        let founding = RoadmapCall::new(RoadmapOpening::Declines { owner }, "{}");

        let told = [laptop.as_ref(), None].map(|agent| {
            let planned = PlannedAdmits::new(codec, &edit, &progress, agent);
            let built = BuiltAdmits::new(codec, &founding, agent);
            let notes = [
                CallAdmits::<()>::note(&planned),
                CallAdmits::<()>::note(&built),
            ];
            notes.map(|note| note.map(|note| codec.agent(note)))
        });

        assert_eq!(told, [[laptop.clone(), laptop.clone()], [None, None]]);
    }

    #[test]
    fn a_send_answers_its_decline_apart_from_a_failure_a_replayed_refusal_and_one_after_the_stored_first_admit()
     {
        let binding = RoadmapBinding::new().unwrap();
        let codec = binding.codec();
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let call = EditCall::declined("update_nodes", "{}");
        let lost = || {
            let report = AdapterReport::new("postgres", "connection lost");
            Err(CallError::Transient(StoreFault::Transient(
                TransientCause::Connection(report),
            )))
        };
        let too_large = IntentResult::Refused(Refusal::new(RefusalCode::TooLarge));
        let stale = IntentResult::Refused(Refusal::new(RefusalCode::Stale));

        let declining = CallProgress::new();
        let _declined = declining.decline(ScopeKey::tree(&binding.codec().scope_tree(tree)));
        let declined = PlannedAdmits::new(codec, &call, &declining, None).answer(lost());

        let progress = CallProgress::new();
        let admits = PlannedAdmits::new(codec, &call, &progress, None);
        let failed = admits.answer(lost());
        let refused = admits.answer(Ok(Admitted::Answered(too_large.clone())));
        let replayed = admits.answer(Ok(Admitted::Stored(too_large.to_json())));

        let resent = CallProgress::new();
        let resent_admits = PlannedAdmits::new(codec, &call, &resent, None);
        let guided = Meta::new("Inner".to_owned()).with_guide("Big guide".to_owned());
        let guide_delta = codec.meta_write_delta(&Write::new(guided, &[MetaRegister::Guide]));
        let subtree_admit = PlannedAdmit::new(
            ScopeRef::new("tree/t_0000000000000002").unwrap(),
            Vec::new(),
            vec![guide_delta.to_json()],
        );
        let holder_admit = PlannedAdmit::new(
            ScopeRef::new("tree/t_0000000000000001").unwrap(),
            Vec::new(),
            vec![Json::Null],
        );
        let pinning_admit = PlannedAdmit::new(
            ScopeRef::new("tree/t_0000000000000003").unwrap(),
            Vec::new(),
            Vec::new(),
        );
        let stored_detail = BTreeMap::from([
            (
                Box::from(CallPlan::FIRST),
                subtree_admit.part(codec).to_json(codec),
            ),
            (Box::from(CallPlan::REPLY), Json::String("{}".into())),
            (Box::from(CallPlan::HEADS), ReadHeads::default().to_json()),
            (
                Box::from(CallPlan::KEPT),
                Json::Array(Box::from([holder_admit.to_json(), pinning_admit.to_json()])),
            ),
        ]);
        let stored_first = Json::Object(Object::new(BTreeMap::from([(
            Box::from("detail"),
            Json::Object(Object::new(stored_detail)),
        )])));
        let _kept = CallAdmits::<()>::next(&resent_admits, &[stored_first]);
        let refused_after_the_first = resent_admits.answer(Ok(Admitted::Answered(stale)));

        let answers = [declined, failed, refused, replayed, refused_after_the_first].map(
            |answer| match answer {
                Ok(CallAnswer::Refused(CallRefusal::Own(refused))) => match refused.landed() {
                    LandedAdmits::Counted { written, unwritten } => {
                        let named = |parts: &[AdmitPart]| {
                            let names: Vec<String> = parts
                                .iter()
                                .map(|part| {
                                    let scope = match part.scope() {
                                        AdmitScope::Account => "account".to_owned(),
                                        AdmitScope::Tree(tree) => tree.text(),
                                        AdmitScope::Overlay(tree) => {
                                            format!("overlay {}", tree.text())
                                        }
                                    };
                                    let meta = part
                                        .meta()
                                        .iter()
                                        .map(|&register| codec.meta_field(register));
                                    format!("{scope} {:?}", meta.collect::<Vec<_>>())
                                })
                                .collect();
                            names.join(" ")
                        };
                        format!(
                            "{} after [{}], not [{}]",
                            refused.stored().code(),
                            named(written),
                            named(unwritten)
                        )
                    }
                    LandedAdmits::Replayed => format!("{} replayed", refused.stored().code()),
                },
                Ok(other) => format!("{other:?}"),
                Err(PlannedFailure::Declined) => "declined".to_owned(),
                Err(PlannedFailure::Call(error)) => format!("failed: {error}"),
            },
        );
        assert_eq!(
            answers,
            [
                "declined",
                "failed: an admit of the call failed, and those before it stand: transient connection failure \
                 (postgres: connection lost)",
                "too-large after [], not []",
                "too-large replayed",
                "stale after [t_0000000000000002 [\"guide\"]], not [t_0000000000000001 []]",
            ]
        );
    }
}
