use std::sync::Arc;

use product_gym::movement::Seeds;
use product_gym::rules::consequences::Consequences;
use product_gym::time::EpochMillis;
use sync_core::digest::RegistryFingerprint;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    Change, Declared, Discovery, Effects, IntentView, Locked, ResolvedPart, Rules, ServerDelta,
};

use crate::declarations::Declarations;
use crate::deltas::ChangeDeltas;
use crate::errors::WireRefusals;
use crate::intent_writes::IntentWrites;
use crate::neighbours::Neighbours;
use crate::stored_rows::StoredRows;

// Gym's rules: the check reads what the intent's writes are about and what stands beside them, and asks the domain.
pub struct GymRules {
    declarations: Arc<Declarations>,
    deltas: ChangeDeltas,
    refusals: Arc<WireRefusals>,
    seeds: Arc<Seeds>,
}

impl GymRules {
    pub fn new(
        declarations: Arc<Declarations>,
        refusals: Arc<WireRefusals>,
        seeds: Arc<Seeds>,
    ) -> Self {
        Self {
            deltas: ChangeDeltas::new(Arc::clone(&declarations)),
            declarations,
            refusals,
            seeds,
        }
    }
}

impl ResolvedPart for GymRules {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.declarations.registry_fingerprint())
    }
}

impl<T: Send> Rules<T> for GymRules {
    // Every gym record lives in its account's one scope, which the admission holds already.
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn check<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        let mut rows =
            StoredRows::new(Arc::clone(&self.declarations), intent.scope()).with_written(joined);
        let writes = IntentWrites::new(&self.declarations, &self.refusals, intent, joined);

        for (gym_type, ids) in writes.subjects()? {
            rows.find(gym_type, &ids, locked).await?;
        }
        let intent_written = writes.intent(&rows)?;
        Neighbours::new(&intent_written).find(&mut rows, &self.seeds, locked).await?;

        let stored = rows.rows(&self.seeds)?;
        let now = EpochMillis::new(intent.server_now().get());
        let settled = Consequences::new(&intent_written, stored, now).settle();
        let changes = settled.map_err(|refusal| self.refusals.refusal(&refusal))?;

        Ok(self.deltas.check_effects(&changes, &rows, intent.scope()))
    }
}
