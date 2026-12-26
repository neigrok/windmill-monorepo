use std::collections::BTreeMap;

use product_roadmap::errors::ForkError;
use product_roadmap::ids::{TreeId, TreeSeq};
use product_roadmap::plans::fork::{
    ForkPlan, ForkRead, ForkRequest, ForkStage, Forked, SourceHeads,
};
use sync_core::codes::RefusalCode;
use sync_core::id::{RecordId, ScopeKey, ScopeRef, TreeId as ScopeTree};
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_server::errors::{RuleError, StoreFault, TransientCause};
use sync_server::ports::product::{IdState, Locked, ServerDelta};
use sync_server::refusal::Refusal;

use crate::calls::built::{BuiltCall, CallPart, Opened, absent};
use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredRefusal;

// The fork's call: what the domain decided from one read, encoded for the engine.
pub struct ForkCall {
    request: ForkRequest,
    read: ForkRead,
    scope: ScopeRef,
    trees: Vec<ScopeTree>,
    planted: Vec<ServerDelta>,
    contents: BTreeMap<TreeId, Vec<ServerDelta>>,
    metas: BTreeMap<TreeId, ServerDelta>,
    pointers: BTreeMap<TreeId, Vec<ServerDelta>>,
}

impl ForkCall {
    pub fn new(codec: &RecordCodec, request: ForkRequest, read: ForkRead) -> Self {
        let Ok(scope) = ScopeRef::new("self/roadmap") else {
            unreachable!("the caller's roadmap scope is a scope reference");
        };
        let trees = read.heads().trees().keys().map(|&tree| codec.scope_tree(tree)).collect();

        let writes = read.planned().map(ForkPlan::writes).ok();
        let roadmaps = writes.iter().flat_map(|writes| writes.roadmaps());
        let overlays = writes.iter().flat_map(|writes| writes.overlays());

        let planted = writes.map(|writes| codec.account_write_deltas(writes.account()));
        let contents = roadmaps
            .clone()
            .map(|(&copy, roadmap)| (copy, codec.roadmap_write_deltas(roadmap)))
            .collect();
        let metas = roadmaps
            .filter_map(|(&copy, roadmap)| Some((copy, codec.meta_write_delta(roadmap.meta()?))))
            .collect();
        let pointers =
            overlays.map(|(&copy, overlay)| (copy, codec.overlay_write_deltas(overlay))).collect();

        Self {
            request,
            read,
            scope,
            trees,
            planted: planted.unwrap_or_default(),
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

    // A refused read or a branch moved since declines, transient and unstored; a held copy id is refused, and stored.
    async fn open<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        locked: &mut L,
    ) -> Result<Opened<Forked>, RuleError> {
        let declined = |tree: TreeId| {
            let scopes = vec![ScopeKey::tree(&codec.scope_tree(tree))];
            RuleError::Store(StoreFault::Transient(TransientCause::Declined { scopes }))
        };

        let Ok(plan) = self.read.planned() else {
            return Err(declined(self.request.source()));
        };

        for (&source, &read_at) in plan.receipt().heads().trees() {
            let scope = match locked.readable(&codec.scope_tree(source)) {
                Ok(scope) => scope,
                Err(RuleError::Refused(_)) => return Err(declined(source)),
                Err(other) => return Err(other),
            };

            let held = locked.head(&scope).map(|head| TreeSeq::new(head.seq().get()));
            if held != Some(read_at) {
                return Err(declined(source));
            }
        }

        let own = locked.own_scope();
        let tree_type = codec.type_decl(RoadmapType::Tree);
        let copies = plan.receipt().copies().values();
        let ids: Vec<RecordId> = copies.map(|copy| RecordId::named(&copy.text())).collect();
        let states = locked.find_id_states(&own, tree_type, &ids).await?;

        for &copy in plan.receipt().copies().values() {
            match states.get(&RecordId::named(&copy.text())) {
                None | Some(IdState::None) => {}
                Some(IdState::Alive { .. } | IdState::Dead { .. } | IdState::Foreign) => {
                    let detail =
                        BTreeMap::from([(Box::from("tree"), Json::String(copy.text().into()))]);
                    let taken = Refusal::new(RefusalCode::IdTaken)
                        .with_detail(Json::Object(Object::new(detail)));
                    return Err(RuleError::Refused(taken));
                }
            }
        }

        Ok(Opened::Planted {
            deltas: self.planted.clone(),
            receipt: plan.receipt().clone(),
        })
    }

    fn opened(&self, answer: &Json) -> Option<Forked> {
        Forked::decode(answer.get("detail")?.get("receipt")?)
    }

    fn stages(&self, receipt: &Forked, finished: &[ForkStage]) -> Vec<ForkStage> {
        self.read.stages(receipt, finished)
    }

    fn stage_scope(&self, codec: &RecordCodec, stage: &ForkStage) -> ScopeRef {
        match stage {
            ForkStage::Content { copy } | ForkStage::Meta { copy } => {
                ScopeRef::Tree(codec.scope_tree(*copy))
            }
            ForkStage::Pointers { copy } => ScopeRef::Overlay(codec.scope_tree(*copy)),
            ForkStage::Deaths | ForkStage::SourceMoved { .. } => self.scope.clone(),
        }
    }

    // A content, meta or pointer stage runs only where this read planned the receipt (`ForkRead::stages`).
    async fn missing<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        receipt: &Forked,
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
            ForkStage::Deaths => {
                let own = locked.own_scope();
                let tree_type = codec.type_decl(RoadmapType::Tree);
                let copies = receipt.copies().values();
                let ids: Vec<RecordId> = copies.map(|copy| RecordId::named(&copy.text())).collect();
                let states = locked.find_id_states(&own, tree_type, &ids).await?;

                let mut deaths = Vec::new();
                for &copy in receipt.copies().values() {
                    let state = states.get(&RecordId::named(&copy.text()));
                    let Some(IdState::Alive { born: Some(born) }) = state else {
                        continue;
                    };
                    deaths.push(codec.tree_death_delta(copy, *born));
                }
                Ok(deaths)
            }
            ForkStage::SourceMoved { tree } => {
                let detail =
                    BTreeMap::from([(Box::from("source"), Json::String(tree.text().into()))]);
                let moved =
                    Refusal::new(RefusalCode::Stale).with_detail(Json::Object(Object::new(detail)));
                Err(RuleError::Refused(moved))
            }
        }
    }

    // A dead stage scope is refused before any builder runs: the copy was deleted before the fork landed.
    fn refusal(&self, stored: &StoredRefusal) -> Option<ForkError> {
        if stored.is(&RefusalCode::IdTaken) {
            let tree = stored.tree("tree")?;
            let id = self.request.copy_id(tree);
            return Some(ForkError::TreeIdTaken { tree, id });
        }
        if stored.is(&RefusalCode::Stale) {
            let tree = stored.tree("source")?;
            return Some(ForkError::SourceMoved { tree });
        }
        if stored.is(&RefusalCode::ScopeDead) {
            let tree = self.read.copy();
            return Some(ForkError::CopyGone { tree });
        }

        None
    }
}

impl CallPart for Forked {
    fn to_json(&self) -> Json {
        let text = |tree: &TreeId| Json::String(tree.text().into());
        let copies =
            self.copies().iter().map(|(source, copy)| (Box::from(source.text()), text(copy)));
        let seqs = |heads: &BTreeMap<TreeId, TreeSeq>| {
            let seqs = heads.iter().map(|(source, seq)| {
                (
                    Box::from(source.text()),
                    Json::Number(Number::count(seq.value())),
                )
            });
            Json::Object(Object::new(seqs.collect()))
        };

        let receipt = BTreeMap::from([
            (Box::from("tree"), text(&self.tree())),
            (
                Box::from("copies"),
                Json::Object(Object::new(copies.collect())),
            ),
            (Box::from("heads"), seqs(self.heads().trees())),
            (Box::from("overlays"), seqs(self.heads().overlays())),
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

        let seqs = |name: &str| -> Option<BTreeMap<TreeId, TreeSeq>> {
            let mut seqs = BTreeMap::new();
            for (source, seq) in part.get(name)?.as_object()?.members() {
                let seq = seq.as_number()?.safe_count()?;
                seqs.insert(TreeId::new(source).ok()?, TreeSeq::new(seq));
            }
            Some(seqs)
        };
        let heads = SourceHeads::new(seqs("heads")?, seqs("overlays")?);

        Some(Forked::new(root, copies, heads))
    }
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
            Self::Pointers { copy } => named("pointers", text(copy)),
            Self::Deaths => named("deaths", Json::Bool(true)),
            Self::SourceMoved { tree } => named("source-moved", text(tree)),
        }
    }

    // A source-moved stage stores its refusal, never itself, so no part names one.
    fn decode(part: &Json) -> Option<Self> {
        let tree = |id: &Json| id.as_str().and_then(|id| TreeId::new(id).ok());
        let [(name, value)] = part.as_object()?.members() else {
            return None;
        };

        match &**name {
            "content" => Some(Self::Content { copy: tree(value)? }),
            "meta" => Some(Self::Meta { copy: tree(value)? }),
            "pointers" => Some(Self::Pointers { copy: tree(value)? }),
            "deaths" => Some(Self::Deaths),
            _ => None,
        }
    }
}
