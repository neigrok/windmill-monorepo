use std::collections::BTreeSet;
use std::slice;
use std::sync::Arc;

use domain::branches::Branches;
use domain::commands::inverses::Undone;
use domain::commands::undo_create_subtree::PlantedSubtree;
use domain::ids::{StepId, TreeId, TreeSeq};
use domain::records::Life;
use sync_core::id::{RecordId, ScopeKey};
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, SkipCode, Undo};
use sync_server::ports::product::{Declared, Locked};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType};
use crate::discovery::{Discovery, OwnerReads};
use crate::errors::WireRefusals;
use crate::held::HeldRows;

// `roadmap.undoCreateSubtree`: loads what the domain's Undo reads, and writes what it answers.
pub struct UndoCreateSubtree<O> {
    codec: Arc<RecordCodec>,
    discovery: Arc<Discovery<O>>,
    refusals: Arc<WireRefusals>,
}

impl<O> UndoCreateSubtree<O> {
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

    pub fn planted(&self, args: &Json) -> Result<PlantedSubtree, Refusal> {
        let input = args.get("input");
        let tree = |name: &str| input?.get(name)?.as_str().and_then(|id| TreeId::new(id).ok());
        let step = input.and_then(|input| input.get("step")?.as_str());
        let step = step.and_then(|id| StepId::new(id).ok());
        let (Some(tree), Some(step), Some(subtree)) = (tree("tree"), step, tree("subtree")) else {
            return Err(Refusal::new(RefusalCode::Invalid));
        };

        Ok(PlantedSubtree::new(tree, step, subtree))
    }

    pub async fn declare<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let planted = self.planted(call.args())?;
        let owner = call.intent().caller();
        let trees = self.discovery.find_trees(locked.storage(), owner).await?;
        let branches = Branches::new(trees.iter().collect());

        let alive = [planted.tree(), planted.subtree()]
            .into_iter()
            .filter(|&tree| branches.tree(tree).is_some_and(Life::present));
        let mut scopes: BTreeSet<ScopeKey> =
            alive.map(|tree| self.codec.tree_scope(tree)).collect();

        let place = planted.place();
        let dying = [planted.subtree()];
        let openers =
            self.discovery.find_openers(locked.storage(), owner, &trees, &dying, Some(&place));
        let openers = openers.await?;
        scopes.extend(self.discovery.opener_scopes(owner, &trees, &openers));
        Ok(Declared::new(scopes))
    }

    pub fn proves(&self, call: &InverseCall<'_>) -> bool {
        let Ok(planted) = self.planted(call.args()) else {
            return false;
        };

        let account = self.codec.account_scope(call.intent().caller());
        self.codec.proves(call.evidence(), &account, &planted.proof())
    }

    pub async fn undo<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError>
    where
        O: OwnerReads<T>,
    {
        let planted = self.planted(call.args())?;
        let owner = call.intent().caller();

        let own = locked.own_scope();
        let subtree = RecordId::named(&planted.subtree().text());
        let tree_type = self.codec.type_decl(RoadmapType::Tree).id();
        let stored = locked.find_stored(&own, tree_type, slice::from_ref(&subtree)).await?;
        let rows = HeldRows::new().with_found(own.key(), stored);

        let overlay = locked.declared(&self.codec.overlay_scope(owner, planted.subtree()))?;
        let written = locked.head(&overlay).map_or(0, |head| head.seq().get());

        let trees = self.discovery.find_trees(locked.storage(), owner).await?;
        let place = planted.place();
        let dying = [planted.subtree()];
        let openers =
            self.discovery.find_openers(locked.storage(), owner, &trees, &dying, Some(&place));
        let openers = openers.await?;

        let branches = Branches::new(trees.iter().collect());
        let rows = match branches.tree(planted.tree()).is_some_and(Life::present) {
            true => {
                let holder = locked.declared(&self.codec.tree_scope(planted.tree()))?;
                let step = RecordId::named(planted.step().as_str());
                let node_type = self.codec.type_decl(RoadmapType::Node).id();
                let steps = locked.find_stored(&holder, node_type, slice::from_ref(&step)).await?;
                rows.with_found(holder.key(), steps)
            }
            false => rows,
        };

        let held = rows.stored(&self.codec)?;
        let undone = planted
            .undo(
                held.tree(planted.subtree()),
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
