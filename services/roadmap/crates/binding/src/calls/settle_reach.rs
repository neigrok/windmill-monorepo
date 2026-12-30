use std::slice;

use domain::closed_roadmaps::ClosedRoots;
use domain::ids::TreeId;
use domain::intent::{MetaRegister, Write};
use sync_core::id::{RecordKey, ScopeRef, TreeId as ScopeTree};
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::product::{Locked, ServerDelta};
use sync_server::ports::store::{RowAddress, Stored};
use sync_server::refusal::RefusalCode;

use crate::calls::built::{BuiltCall, CallPart, NoStage, Opened};
use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredRefusal;

// A closing, or its end, as one call in the owner's name: the root's reach, which the rules then lead down its branch.
pub struct ReachCall {
    root: TreeId,
    closed: ClosedRoots,
    scope: ScopeRef,
}

// The root is gone: deleted, or its owner erased, since the closing was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootGone;

impl ReachCall {
    pub fn new(codec: &RecordCodec, root: TreeId, closed: ClosedRoots) -> Self {
        Self {
            root,
            closed,
            scope: ScopeRef::Tree(codec.scope_tree(root)),
        }
    }
}

impl BuiltCall for ReachCall {
    type Receipt = TreeId;
    type Stage = NoStage;
    type Refusal = RootGone;

    fn tool(&self) -> &'static str {
        "settle_reach"
    }

    fn args(&self) -> Json {
        Json::String(self.root.text().into())
    }

    fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    fn trees(&self) -> &[ScopeTree] {
        &[]
    }

    // Nothing where the reach stands so already: every admission that moves it settles the branch with it.
    async fn open<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        locked: &mut L,
    ) -> Result<Opened<TreeId>, RuleError> {
        let own = locked.own_scope();
        let meta_type = codec.type_decl(RoadmapType::Meta);
        let stored = locked.find_stored(&own, meta_type, slice::from_ref(&codec.meta_id())).await?;

        let mut deltas = Vec::new();
        for stored in stored {
            let row = match stored {
                Stored::Row(row) => row,
                Stored::Spent(_) => continue,
            };
            let key = RecordKey::new(meta_type.id(), row.id().clone());
            let address = RowAddress::new(own.key().clone(), key);
            let meta = codec.meta(&address, row.record())?;

            let reach = self.closed.reach(self.root, &meta);
            if reach != meta.reach() {
                let write = Write::new(meta.with_reach(reach), &[MetaRegister::Reach]);
                deltas.push(codec.meta_write_delta(&write));
            }
        }

        Ok(Opened::Planted {
            deltas,
            receipt: self.root,
        })
    }

    fn opened(&self, answer: &Json) -> Option<TreeId> {
        TreeId::decode(answer.get("detail")?.get("receipt")?)
    }

    fn stages(&self, _receipt: &TreeId, _finished: &[NoStage]) -> Vec<NoStage> {
        Vec::new()
    }

    fn stage_scope(&self, _codec: &RecordCodec, stage: &NoStage) -> ScopeRef {
        match *stage {}
    }

    async fn missing<T, L: Locked<T>>(
        &self,
        _codec: &RecordCodec,
        _receipt: &TreeId,
        stage: &NoStage,
        _locked: &mut L,
    ) -> Result<Vec<ServerDelta>, RuleError> {
        match *stage {}
    }

    fn refusal(&self, stored: &StoredRefusal) -> Option<RootGone> {
        stored.is(&RefusalCode::NotFound).then_some(RootGone)
    }
}
