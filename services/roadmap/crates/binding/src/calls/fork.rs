use std::collections::{BTreeMap, BTreeSet};

use domain::account::Account;
use domain::errors::ForkError;
use domain::ids::{AccountId, TreeId};
use domain::plans::fork::{ForkRequest, Forked};
use domain::plans::planned::Planned;
use sync_core::id::{RecordId, ScopeKey, ScopeRef, TreeId as ScopeTree};
use sync_core::json::{Json, Object};
use sync_core::seq::Seq;
use sync_server::errors::{RuleError, StoreFault, TransientCause};
use sync_server::ports::product::{IdState, Locked, ServerDelta};
use sync_server::ports::store::ScopeHead;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::calls::built::{BuiltCall, CallPart, Opened, absent};
use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredRefusal;

// The fork's call (roadmap-service.md §5.4): planned from one read of the source, that read checked under the lock.
pub struct ForkCall {
    request: ForkRequest,
    forked: Forked,
    heads: BTreeMap<ScopeKey, Seq>,
    depths: BTreeMap<TreeId, usize>,
    scope: ScopeRef,
    trees: Vec<ScopeTree>,
    planted: Vec<ServerDelta>,
    contents: BTreeMap<TreeId, Vec<ServerDelta>>,
    metas: BTreeMap<TreeId, ServerDelta>,
    pointers: BTreeMap<TreeId, Vec<ServerDelta>>,
}

impl ForkCall {
    pub fn new(
        codec: &RecordCodec,
        source: &Account,
        forker: &AccountId,
        heads: &[ScopeHead],
        request: ForkRequest,
        planned: Planned<Forked>,
    ) -> Self {
        let Ok(scope) = ScopeRef::new("self/roadmap") else {
            unreachable!("the caller's roadmap scope is a scope reference");
        };
        let branch = source.branch(request.source());
        let trees = branch.keys().map(|&tree| codec.scope_tree(tree)).collect();
        let heads = heads.iter().map(|head| (head.key().clone(), head.seq())).collect();

        let forked = planned.receipt().clone();
        let depths = forked
            .copies()
            .iter()
            .filter_map(|(source, &copy)| Some((copy, *branch.get(source)?)))
            .collect();
        let writes = planned.writes();
        let mut contents = BTreeMap::new();
        let mut metas = BTreeMap::new();
        let mut pointers = BTreeMap::new();
        for &copy in forked.copies().values() {
            if let Some(roadmap) = writes.roadmap(copy) {
                contents.insert(copy, codec.roadmap_write_deltas(roadmap));
                metas.extend(roadmap.meta().map(|meta| (copy, codec.meta_write_delta(meta))));
            }
            if forker == source.owner()
                && let Some(overlay) = writes.overlay(copy)
            {
                pointers.insert(copy, codec.overlay_write_deltas(overlay));
            }
        }

        Self {
            request,
            forked,
            heads,
            depths,
            scope,
            trees,
            planted: codec.account_write_deltas(writes.account()),
            contents,
            metas,
            pointers,
        }
    }
}

impl BuiltCall for ForkCall {
    type Receipt = Forked;
    type Stage = ForkStage;
    type Refusal = ForkError;

    fn tool(&self) -> &'static str {
        "fork"
    }

    // An absent id or title digests as empty, as the C++ door's did.
    fn args(&self) -> Json {
        let text = |value: String| Json::String(value.into());
        let id = self.request.id().map(TreeId::text).unwrap_or_default();
        let title = self.request.title().map(|title| title.as_str().to_owned());
        let args = BTreeMap::from([
            (Box::from("id"), text(id)),
            (Box::from("source"), text(self.request.source().text())),
            (Box::from("title"), text(title.unwrap_or_default())),
        ]);
        Json::Object(Object::new(args))
    }

    fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    fn trees(&self) -> &[ScopeTree] {
        &self.trees
    }

    // An unreadable root refuses; any other change to the branch since the read answers transient, to be read again.
    async fn open<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        locked: &mut L,
    ) -> Result<Opened<Forked>, RuleError> {
        let named = |code: RefusalCode, name: &str, tree: TreeId| {
            let detail = BTreeMap::from([(Box::from(name), Json::String(tree.text().into()))]);
            RuleError::Refused(Refusal::new(code).with_detail(Json::Object(Object::new(detail))))
        };
        let root = codec.scope_tree(self.request.source());

        for tree in &self.trees {
            let moved = || {
                let scopes = vec![ScopeKey::tree(tree)];
                RuleError::Store(StoreFault::Transient(TransientCause::Moved { scopes }))
            };
            let scope = match locked.readable(tree) {
                Ok(scope) => scope,
                Err(RuleError::Refused(_)) if *tree == root => {
                    return Err(named(
                        RefusalCode::NotFound,
                        "source",
                        self.request.source(),
                    ));
                }
                Err(RuleError::Refused(_)) => return Err(moved()),
                Err(other) => return Err(other),
            };

            let read = self.heads.get(&ScopeKey::tree(tree)).copied();
            if locked.head(&scope).map(ScopeHead::seq) != read {
                return Err(moved());
            }
        }

        let own = locked.own_scope();
        let tree_type = codec.type_decl(RoadmapType::Tree);
        let copies: Vec<RecordId> =
            self.forked.copies().values().map(|copy| RecordId::named(&copy.text())).collect();
        let states = locked.find_id_states(&own, tree_type, &copies).await?;
        for &copy in self.forked.copies().values() {
            match states.get(&RecordId::named(&copy.text())) {
                None | Some(IdState::None) => {}
                Some(IdState::Alive { .. } | IdState::Dead { .. } | IdState::Foreign) => {
                    return Err(named(RefusalCode::IdTaken, "tree", copy));
                }
            }
        }

        Ok(Opened::new(self.planted.clone(), self.forked.clone()))
    }

    // C++ DoorForks' order: contents, subtree metas deepest first, deaths, the owner's pointers, the root's meta last.
    fn stages(&self, receipt: &Forked) -> Vec<ForkStage> {
        let mut standing: Vec<(usize, TreeId)> = receipt
            .copies()
            .values()
            .filter_map(|&copy| Some((*self.depths.get(&copy)?, copy)))
            .collect();
        standing.sort();
        let copies = receipt.copies().values();
        let fallen: BTreeSet<TreeId> =
            copies.filter(|copy| !self.depths.contains_key(copy)).copied().collect();

        let mut stages: Vec<ForkStage> =
            standing.iter().map(|&(_, copy)| ForkStage::Content { copy }).collect();

        let subtrees = standing.iter().rev().filter(|&&(_, copy)| copy != receipt.tree());
        stages.extend(subtrees.map(|&(_, copy)| ForkStage::Meta { copy }));

        if !fallen.is_empty() {
            stages.push(ForkStage::Deaths { copies: fallen });
        }

        let opened = standing.iter().filter(|(_, copy)| self.pointers.contains_key(copy));
        stages.extend(opened.map(|&(_, copy)| ForkStage::Pointers { copy }));

        stages.push(ForkStage::Meta {
            copy: receipt.tree(),
        });
        stages
    }

    fn stage_scope(&self, codec: &RecordCodec, stage: &ForkStage) -> ScopeRef {
        match stage {
            ForkStage::Content { copy } | ForkStage::Meta { copy } => {
                ScopeRef::Tree(codec.scope_tree(*copy))
            }
            ForkStage::Pointers { copy } => ScopeRef::Overlay(codec.scope_tree(*copy)),
            ForkStage::Deaths { .. } => self.scope.clone(),
        }
    }

    async fn missing<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        stage: &ForkStage,
        locked: &mut L,
    ) -> Result<Vec<ServerDelta>, RuleError> {
        match stage {
            ForkStage::Content { copy } => {
                let content = self.contents.get(copy).map_or(&[][..], Vec::as_slice);
                absent(locked, content).await
            }
            ForkStage::Meta { copy } => {
                let meta = self.metas.get(copy).map_or(&[][..], std::slice::from_ref);
                absent(locked, meta).await
            }
            ForkStage::Pointers { copy } => {
                let pointers = self.pointers.get(copy).map_or(&[][..], Vec::as_slice);
                absent(locked, pointers).await
            }
            ForkStage::Deaths { copies } => {
                let own = locked.own_scope();
                let tree_type = codec.type_decl(RoadmapType::Tree);
                let ids: Vec<RecordId> =
                    copies.iter().map(|copy| RecordId::named(&copy.text())).collect();
                let states = locked.find_id_states(&own, tree_type, &ids).await?;

                let mut deaths = Vec::new();
                for &copy in copies {
                    let state = states.get(&RecordId::named(&copy.text()));
                    let Some(IdState::Alive { born: Some(born) }) = state else {
                        continue;
                    };
                    deaths.push(codec.tree_death_delta(copy, *born));
                }
                Ok(deaths)
            }
        }
    }

    fn refusal(&self, stored: &StoredRefusal) -> Option<ForkError> {
        if stored.is(&RefusalCode::NotFound) {
            let tree = stored.tree("source")?;
            return Some(ForkError::NoSuchTree { tree });
        }
        if stored.is(&RefusalCode::IdTaken) {
            let tree = stored.tree("tree")?;
            return Some(ForkError::TreeIdTaken { tree });
        }

        None
    }
}

impl CallPart for Forked {
    fn to_json(&self) -> Json {
        let text = |tree: &TreeId| Json::String(tree.text().into());
        let copies =
            self.copies().iter().map(|(source, copy)| (Box::from(source.text()), text(copy)));
        let receipt = BTreeMap::from([
            (Box::from("tree"), text(&self.tree())),
            (
                Box::from("copies"),
                Json::Object(Object::new(copies.collect())),
            ),
        ]);
        Json::Object(Object::new(receipt))
    }

    fn decode(part: &Json) -> Option<Self> {
        let tree = |id: &Json| id.as_str().and_then(|id| TreeId::new(id).ok());
        let root = tree(part.get("tree")?)?;

        let mut copies = BTreeMap::new();
        for (source, copy) in part.get("copies")?.as_object()?.members() {
            copies.insert(TreeId::new(source).ok()?, tree(copy)?);
        }
        Some(Forked::new(root, copies))
    }
}

// One stage of a fork: a copy's content, its meta, the copies that die, or the owner's pointers in a copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForkStage {
    Content { copy: TreeId },
    Meta { copy: TreeId },
    Deaths { copies: BTreeSet<TreeId> },
    Pointers { copy: TreeId },
}

impl CallPart for ForkStage {
    fn to_json(&self) -> Json {
        let text = |tree: &TreeId| Json::String(tree.text().into());
        let named = |name: &str, value: Json| {
            Json::Object(Object::new(BTreeMap::from([(Box::from(name), value)])))
        };
        match self {
            Self::Content { copy } => named("content", text(copy)),
            Self::Meta { copy } => named("meta", text(copy)),
            Self::Deaths { copies } => {
                named("deaths", Json::Array(copies.iter().map(text).collect()))
            }
            Self::Pointers { copy } => named("pointers", text(copy)),
        }
    }

    fn decode(part: &Json) -> Option<Self> {
        let tree = |id: &Json| id.as_str().and_then(|id| TreeId::new(id).ok());
        let [(name, value)] = part.as_object()?.members() else {
            return None;
        };

        match &**name {
            "content" => Some(Self::Content { copy: tree(value)? }),
            "meta" => Some(Self::Meta { copy: tree(value)? }),
            "pointers" => Some(Self::Pointers { copy: tree(value)? }),
            "deaths" => {
                let copies = value.as_array()?.iter().map(tree).collect::<Option<_>>()?;
                Some(Self::Deaths { copies })
            }
            _ => None,
        }
    }
}
