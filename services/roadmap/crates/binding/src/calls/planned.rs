use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use domain::ids::{TreeId, TreeSeq};
use domain::intent::Writes;
use domain::records::Life;
use sync_core::clock::EpochMs;
use sync_core::id::{ScopeKey, ScopeRef, TreeId as ScopeTree};
use sync_core::json::{Json, Object};
use sync_core::seq::Seq;
use sync_server::admission::result::Admitted;
use sync_server::errors::{RuleError, StoreFault, TransientCause};
use sync_server::ports::call::{Built, BuiltDeltas, CallAdmits, Initial, IntentBuilder};
use sync_server::ports::product::{Locked, ServerDelta};
use sync_server::ports::store::{ReadTransaction, ScopeHead};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::calls::built::CallAnswer;
use crate::codec::RecordCodec;
use crate::errors::{CallRefusal, StoredRefusal};

// A call whose admits one plan fixed (§7.2); without a request, several admits are lawful only by §7.3's busy rule.
pub trait PlannedCall: Send + Sync {
    fn tool(&self) -> &'static str;

    fn args(&self) -> &Json;

    fn plan(&self) -> &CallPlan;
}

// The heads a plan's read found, by scope; a scope absent or dead stands at zero, as one its admission creates.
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
        let alive = found.iter().filter(|head| head.is_alive());

        Ok(ReadHeads {
            seqs: alive.map(|head| (head.key().clone(), head.seq())).collect(),
        })
    }

    pub fn seq(&self, scope: &ScopeKey) -> Seq {
        self.seqs.get(scope).copied().unwrap_or(Seq::ZERO)
    }
}

// One admit a plan fixed: the scope it writes, the trees it names, and its deltas as the wire writes them.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedAdmit {
    scope: ScopeRef,
    trees: Vec<ScopeTree>,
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

    // The same admit naming these trees besides its own, but the one its scope is: the trees it pins as the first.
    pub fn naming(self, trees: &[ScopeTree]) -> Self {
        let own = match &self.scope {
            ScopeRef::Tree(tree) => Some(tree),
            ScopeRef::Overlay(_) | ScopeRef::Product(_) | ScopeRef::Device(_) => None,
        };
        let named = trees.iter().filter(|&tree| Some(tree) != own).cloned();
        let trees = self.trees.into_iter().chain(named).collect();

        PlannedAdmit::new(self.scope, trees, self.deltas)
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn trees(&self) -> &[ScopeTree] {
        &self.trees
    }

    pub fn deltas(&self) -> &[Json] {
        &self.deltas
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
    pub const KEPT: &str = "kept";
    pub const GONE: &str = "tree";

    // The seq the edited tree stands at once a plan's call lands: one past the head it read where the plan writes it.
    pub fn landing_seq(tree: TreeId, read_at: TreeSeq, writes: &Writes) -> TreeSeq {
        let writes_tree = writes.roadmap(tree).is_some_and(|roadmap| !roadmap.is_empty());

        match writes_tree {
            true => TreeSeq::new(read_at.value() + 1),
            false => read_at,
        }
    }

    // Whether a send that failed may have landed its first admit and not those it kept: only a request resumes it.
    pub fn may_land_partly(&self) -> bool {
        match self {
            CallPlan::Admits { kept, .. } => !kept.is_empty(),
            CallPlan::Declined { .. } => false,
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

    pub fn declined(&self) -> bool {
        self.declined.load(Ordering::SeqCst)
    }

    // What the call answered, fresh or stored: the reply its admits kept, or why one was refused and after how many.
    pub fn answer(&self, admitted: &Admitted) -> CallAnswer<String, PlannedRefusal> {
        let answered = admitted.to_json();

        if let Some(code) = answered.get("code").and_then(Json::as_str) {
            let stored = StoredRefusal::new(code, answered.get("detail"));
            if stored.is(&RefusalCode::RequestConflict) {
                return CallAnswer::Refused(CallRefusal::RequestConflict);
            }
            if stored.is(&RefusalCode::RequestRunning) {
                return CallAnswer::Refused(CallRefusal::RequestRunning);
            }
            let landed = self.landed.load(Ordering::SeqCst);
            return CallAnswer::Refused(CallRefusal::Own(PlannedRefusal::new(stored, landed)));
        }

        let reply = answered.get("detail").and_then(|detail| detail.get(CallPlan::REPLY));
        match reply.and_then(Json::as_str) {
            Some(reply) => CallAnswer::Done(reply.to_owned()),
            None => CallAnswer::Undecoded { code: None },
        }
    }
}

// A planned call's refusal as its admit stored it, and how many of its admits landed before the one refused.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedRefusal {
    stored: StoredRefusal,
    landed: usize,
}

impl PlannedRefusal {
    pub fn new(stored: StoredRefusal, landed: usize) -> Self {
        Self { stored, landed }
    }

    pub fn stored(&self) -> &StoredRefusal {
        &self.stored
    }

    pub fn landed(&self) -> usize {
        self.landed
    }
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
        let reply = detail.get(CallPlan::REPLY)?.clone();

        Some(PlannedBuilder::Kept { admit, reply })
    }
}

// One admit of a planned call: the first pinned to its read heads, a refused plan's declining, or a kept one.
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
        }
    }

    // A moved head or gone tree declines the first, unstored; a kept admit's gone tree is refused and stored.
    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        let declined = |progress: &CallProgress, scope: ScopeKey| {
            progress.declined.store(true, Ordering::SeqCst);
            let scopes = vec![scope];
            RuleError::Store(StoreFault::Transient(TransientCause::Moved { scopes }))
        };

        let (admit, detail) = match self {
            Self::Declining { progress, .. } => {
                return Err(declined(progress, locked.own_scope().key().clone()));
            }
            Self::Pinned {
                admit,
                heads,
                kept,
                reply,
                progress,
            } => {
                let own = locked.own_scope();
                let held = locked.head(&own).map_or(Seq::ZERO, ScopeHead::seq);
                if held != heads.seq(own.key()) {
                    return Err(declined(progress, own.key().clone()));
                }

                for tree in admit.trees() {
                    let scope = match locked.readable(tree) {
                        Ok(scope) => scope,
                        Err(RuleError::Refused(_)) => {
                            return Err(declined(progress, ScopeKey::tree(tree)));
                        }
                        Err(other) => return Err(other),
                    };
                    let held = locked.head(&scope).map_or(Seq::ZERO, ScopeHead::seq);
                    if held != heads.seq(scope.key()) {
                        return Err(declined(progress, scope.key().clone()));
                    }
                }

                let kept = kept.iter().map(PlannedAdmit::to_json).collect();
                let detail = BTreeMap::from([
                    (Box::from(CallPlan::REPLY), Json::String((*reply).into())),
                    (Box::from(CallPlan::KEPT), Json::Array(kept)),
                ]);
                (*admit, detail)
            }
            Self::Kept { admit, reply } => {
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
