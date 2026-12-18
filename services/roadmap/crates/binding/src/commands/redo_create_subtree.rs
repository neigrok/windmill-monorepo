use std::sync::Arc;

use domain::commands::inverses::Undone;
use domain::commands::redo_create_subtree::Replanting;
use domain::roadmap::Roadmap;
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, SkipCode, Undo};
use sync_server::ports::product::{Declared, Locked};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::RecordCodec;
use crate::commands::create_subtree::CreateSubtree;
use crate::discovery::{Discovery, OwnerReads};
use crate::errors::WireRefusals;
use crate::held::HeldRows;

// `roadmap.redoCreateSubtree`: loads the holder as `roadmap.createSubtree` does, and plants what the domain answers.
pub struct RedoCreateSubtree<O> {
    codec: Arc<RecordCodec>,
    planter: CreateSubtree<O>,
    refusals: Arc<WireRefusals>,
}

impl<O> RedoCreateSubtree<O> {
    pub fn new(
        codec: Arc<RecordCodec>,
        discovery: Arc<Discovery<O>>,
        refusals: Arc<WireRefusals>,
    ) -> Self {
        Self {
            planter: CreateSubtree::new(Arc::clone(&codec), discovery, Arc::clone(&refusals)),
            codec,
            refusals,
        }
    }

    pub fn replanting(&self, args: &Json) -> Result<Replanting, Refusal> {
        let input = args.get("input").ok_or_else(|| Refusal::new(RefusalCode::Invalid))?;
        let planting = self.planter.planting(input)?;
        Ok(Replanting::new(planting))
    }

    pub async fn declare<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let replanting = self.replanting(call.args())?;
        let owner = call.intent().caller();

        let reached = self.planter.reached(replanting.planting(), owner, locked.storage());
        Ok(Declared::new(reached.await?))
    }

    pub fn proves(&self, call: &InverseCall<'_>) -> bool {
        let Ok(replanting) = self.replanting(call.args()) else {
            return false;
        };

        let account = self.codec.account_scope(call.intent().caller());
        self.codec.proves(call.evidence(), &account, &replanting.proof())
    }

    pub async fn undo<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        let replanting = self.replanting(call.args())?;
        let planting = replanting.planting();

        let found = self.planter.find_holder(planting, HeldRows::new(), locked);
        let (rows, proposed) = found.await?;
        let held = rows.stored(&self.codec)?;
        let empty = Roadmap::empty(planting.tree());
        let holder = held.roadmap(planting.tree()).unwrap_or(&empty);

        let undone = replanting
            .replant(holder, proposed)
            .map_err(|refusal| self.refusals.command_refusal(&refusal))?;

        match undone {
            Undone::Applied(changes) => {
                let account = self.codec.account_scope(call.intent().caller());
                Ok(Undo::Applied {
                    effects: self.codec.command_effects(&changes, &account, rows.stamps()),
                    write: self.codec.planted_writes(&changes),
                })
            }
            Undone::ScopeChanged => Ok(Undo::Skipped(SkipCode::ScopeChanged)),
        }
    }
}
