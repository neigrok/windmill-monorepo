use std::collections::BTreeSet;
use std::sync::Arc;

use product_gym::commands::start_workout::{StartAnswer, StartWorkout};
use product_gym::ids::WorkoutId;
use product_gym::intent::Named;
use product_gym::workout::Workout;
use sync_core::id::RecordId;
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, Locked, OwnScope, WriteEntry};

use crate::commands::call_args::CallArgs;
use crate::declarations::GymType;
use crate::desk::GymDesk;
use crate::log_tables::WorkoutTable;
use crate::receipts::{Receipt, ReceiptKind, ReceiptTable};
use crate::wire::WireValue;

// `gym.start`: a workout under the id its device minted, or the one that is open already.
pub struct Start<W, C> {
    desk: Arc<GymDesk<W, C>>,
}

impl<W, C> Start<W, C> {
    pub fn new(desk: Arc<GymDesk<W, C>>) -> Self {
        Self { desk }
    }

    pub async fn find_receipt<T, O>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<Receipt>, RuleError>
    where
        O: OwnScope<T>,
        C: ReceiptTable<T>,
    {
        let called = CallArgs::new(call.args()).required("id", WireValue::text)?;
        self.desk.find_receipt(call.intent().caller(), ReceiptKind::Start, called, own).await
    }

    // A receipt answers by the workout the first call began or joined, whatever has become of it.
    pub async fn run<T, L>(
        &self,
        call: &CommandCall<'_>,
        receipt: Option<Receipt>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError>
    where
        L: Locked<T>,
        W: WorkoutTable<T>,
        C: ReceiptTable<T>,
    {
        let args = CallArgs::new(call.args());
        let called = args.required("id", WireValue::workout_id)?;
        let started_at = args.required("startedAt", WireValue::instant)?;
        let joins_open = args.required("joinOpenSession", WireValue::flag)?;
        let routine = args.optional("routineId", WireValue::text)?;
        let now = self.desk.now(call);

        let answered = receipt.as_ref().and_then(Receipt::result);
        let resolved = answered.and_then(|id| WorkoutId::new(id).ok()).unwrap_or(called.clone());

        let mut rows = self.desk.rows(call.intent().scope());
        self.desk.find_open(call.intent().caller(), &mut rows, locked).await?;
        rows.find(
            GymType::Workout,
            &BTreeSet::from([resolved.as_str()]),
            locked,
        )
        .await?;
        rows.find(GymType::Routine, &routine.into_iter().collect(), locked).await?;

        let held = match rows.named::<Workout>(resolved.as_str())? {
            Named::Unknown if receipt.is_some() => Named::Dead,
            held @ (Named::Unknown | Named::Foreign | Named::Dead | Named::Alive(_)) => held,
        };
        let open = rows.open_workouts()?;
        let routine = routine.map(|id| rows.named(id)).transpose()?;
        let started = StartWorkout::new(resolved, started_at, routine, joins_open)
            .run(&held, &open, now)
            .map_err(|refusal| self.desk.refused(refusal))?;

        let changes = started.changes();
        let left = |workout: &Workout| {
            Receipt::start(&called, call.sent_args()).with_result(workout.id().as_str())
        };
        let standing = match started.answer() {
            StartAnswer::Created(workout) => {
                self.desk.add_receipt(call.intent().caller(), left(workout), locked).await?;
                return Ok(self.desk.answer(call, changes, &rows));
            }
            StartAnswer::Joined(workout) => {
                self.desk.add_receipt(call.intent().caller(), left(workout), locked).await?;
                Some(workout.id())
            }
            StartAnswer::Standing(workout) => Some(workout.id()),
            StartAnswer::Deleted(_) => None,
        };

        let row = standing.and_then(|id| rows.row(GymType::Workout, id.as_str()));
        let called = RecordId::named(called.as_str());
        let writes = row.map(|row| WriteEntry::resolved(row, &called)).into_iter().collect();
        Ok(self.desk.answer_with(call, changes, writes, &rows))
    }
}
