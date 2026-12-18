use std::slice;
use std::sync::Arc;

use domain::branches::Branches;
use domain::commands::inverses::Undone;
use domain::commands::undo_create_roadmap::CreatedRoadmap;
use domain::ids::{TreeId, TreeSeq};
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, SkipCode, Undo};
use sync_server::ports::product::{Declared, Locked};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType};
use crate::discovery::{Discovery, OwnerReads};
use crate::errors::WireRefusals;
use crate::held::HeldRows;

// `roadmap.undoCreateRoadmap`: loads what the domain's Undo reads, and writes what it answers.
pub struct UndoCreateRoadmap<O> {
    codec: Arc<RecordCodec>,
    discovery: Arc<Discovery<O>>,
    refusals: Arc<WireRefusals>,
}

impl<O> UndoCreateRoadmap<O> {
    pub fn new(
        codec: Arc<RecordCodec>,
        discovery: Arc<Discovery<O>>,
        refusals: Arc<WireRefusals>,
    ) -> Self {
        Self {
            codec,
            discovery,
            refusals,
        }
    }

    pub fn created(&self, args: &Json) -> Result<CreatedRoadmap, Refusal> {
        let tree = args.get("input").and_then(|input| input.get("tree")?.as_str());
        let tree = tree.and_then(|tree| TreeId::new(tree).ok());
        let tree = tree.ok_or_else(|| Refusal::new(RefusalCode::Invalid))?;
        Ok(CreatedRoadmap::new(tree))
    }

    pub async fn declare<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let created = self.created(call.args())?;
        let owner = call.intent().caller();
        let trees = self.discovery.find_trees(locked.storage(), owner).await?;

        let dying = [created.tree()];
        let openers = self.discovery.find_openers(locked.storage(), owner, &trees, &dying, None);
        let openers = openers.await?;
        Ok(Declared::new(
            self.discovery.opener_scopes(owner, &trees, &openers),
        ))
    }

    pub fn proves(&self, call: &InverseCall<'_>) -> bool {
        let Ok(created) = self.created(call.args()) else {
            return false;
        };

        let account = self.codec.account_scope(call.intent().caller());
        self.codec.proves(call.evidence(), &account, &created.proof())
    }

    pub async fn undo<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError>
    where
        O: OwnerReads<T>,
    {
        let created = self.created(call.args())?;
        let owner = call.intent().caller();

        let own = locked.own_scope();
        let tree = RecordId::named(&created.tree().text());
        let tree_type = self.codec.type_decl(RoadmapType::Tree).id();
        let stored = locked.find_stored(&own, tree_type, slice::from_ref(&tree)).await?;
        let rows = HeldRows::new().with_found(own.key(), stored);

        let overlay = locked.declared(&self.codec.overlay_scope(owner, created.tree()))?;
        let written = locked.head(&overlay).map_or(0, |head| head.seq().get());

        let trees = self.discovery.find_trees(locked.storage(), owner).await?;
        let dying = [created.tree()];
        let openers = self.discovery.find_openers(locked.storage(), owner, &trees, &dying, None);
        let openers = openers.await?;

        let held = rows.stored(&self.codec)?;
        let branches = Branches::new(trees.iter().collect());
        let undone = created
            .undo(
                &branches,
                held.tree(created.tree()),
                TreeSeq::new(written),
                &openers,
            )
            .map_err(|refusal| self.refusals.command_refusal(&refusal))?;

        match undone {
            Undone::Applied(changes) => Ok(Undo::Applied {
                effects: self.codec.command_effects(&changes, own.key(), rows.stamps()),
                write: Vec::new(),
            }),
            Undone::ScopeChanged => Ok(Undo::Skipped(SkipCode::ScopeChanged)),
        }
    }
}
