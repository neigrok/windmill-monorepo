use std::collections::BTreeSet;
use std::sync::Arc;

use product_gym::changes::Changes;
use product_gym::errors::Refusal;
use product_gym::ids::WorkoutId;
use product_gym::movement::Seeds;
use product_gym::time::EpochMillis;
use product_gym::workout::Span;
use sync_core::id::{AccountId, ScopeKey};
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, OwnScope, WriteEntry};

use crate::declarations::{Declarations, GymLink, GymType};
use crate::deltas::ChangeDeltas;
use crate::errors::WireRefusals;
use crate::log_tables::WorkoutTable;
use crate::receipts::{Receipt, ReceiptKind, ReceiptTable};
use crate::stored_rows::StoredRows;

// What every command and every door's write works with: the rows it reads, the log's workouts, its receipt, its answer.
pub struct GymDesk<W, C> {
    declarations: Arc<Declarations>,
    deltas: ChangeDeltas,
    refusals: Arc<WireRefusals>,
    seeds: Arc<Seeds>,
    workouts: Arc<W>,
    receipts: Arc<C>,
}

impl<W, C> GymDesk<W, C> {
    pub fn new(
        declarations: Arc<Declarations>,
        refusals: Arc<WireRefusals>,
        seeds: Arc<Seeds>,
        workouts: Arc<W>,
        receipts: Arc<C>,
    ) -> Self {
        Self {
            deltas: ChangeDeltas::new(Arc::clone(&declarations)),
            declarations,
            refusals,
            seeds,
            workouts,
            receipts,
        }
    }

    pub fn declarations(&self) -> &Arc<Declarations> {
        &self.declarations
    }

    pub fn deltas(&self) -> &ChangeDeltas {
        &self.deltas
    }

    pub fn seeds(&self) -> &Seeds {
        &self.seeds
    }

    pub fn rows(&self, scope: &ScopeKey) -> StoredRows {
        StoredRows::new(Arc::clone(&self.declarations), scope)
    }

    pub fn now(&self, call: &CommandCall<'_>) -> EpochMillis {
        EpochMillis::new(call.intent().server_now().get())
    }

    pub fn refused(&self, refusal: Refusal) -> RuleError {
        RuleError::Refused(self.refusals.refusal(&refusal))
    }

    pub fn repeat_differs(&self) -> RuleError {
        RuleError::Refused(self.refusals.repeat_differs())
    }

    pub fn answer(
        &self,
        call: &CommandCall<'_>,
        changes: &Changes,
        rows: &StoredRows,
    ) -> CommandOutcome {
        self.deltas.answer(changes, rows, call.intent().scope())
    }

    pub fn answer_with(
        &self,
        call: &CommandCall<'_>,
        changes: &Changes,
        writes: Vec<WriteEntry>,
        rows: &StoredRows,
    ) -> CommandOutcome {
        self.deltas.answer_with(changes, writes, rows, call.intent().scope())
    }

    // The open workouts with their sets: the log says which, and the engine's rows what they are.
    pub async fn find_open<T, O>(
        &self,
        account: &AccountId,
        rows: &mut StoredRows,
        own: &mut O,
    ) -> Result<(), RuleError>
    where
        O: OwnScope<T>,
        W: WorkoutTable<T>,
    {
        let open = self.workouts.find_open(own.storage(), account).await?;

        let ids: BTreeSet<&str> = open.iter().map(WorkoutId::as_str).collect();
        rows.find(GymType::Workout, &ids, own).await?;
        rows.find_linked(GymLink::SetWorkout, &ids, own).await
    }

    // The first finished workout but its own that the span crosses, read as the engine holds it.
    pub async fn find_crossed<T, O>(
        &self,
        account: &AccountId,
        span: Span,
        own_id: &WorkoutId,
        rows: &mut StoredRows,
        own: &mut O,
    ) -> Result<(), RuleError>
    where
        O: OwnScope<T>,
        W: WorkoutTable<T>,
    {
        let crossed =
            self.workouts.find_first_crossed(own.storage(), account, span, own_id).await?;

        let ids = crossed.iter().map(WorkoutId::as_str).collect();
        rows.find(GymType::Workout, &ids, own).await
    }

    pub async fn find_receipt<T, O>(
        &self,
        account: &AccountId,
        kind: ReceiptKind,
        id: &str,
        own: &mut O,
    ) -> Result<Option<Receipt>, RuleError>
    where
        O: OwnScope<T>,
        C: ReceiptTable<T>,
    {
        Ok(self.receipts.find(own.storage(), account, kind, id).await?)
    }

    // Written beside the change it answers for, so a refusal later in the admission takes both back.
    pub async fn add_receipt<T, O>(
        &self,
        account: &AccountId,
        receipt: Receipt,
        own: &mut O,
    ) -> Result<(), RuleError>
    where
        O: OwnScope<T>,
        C: ReceiptTable<T>,
    {
        Ok(self.receipts.add(own.storage(), account, &[receipt]).await?)
    }
}
