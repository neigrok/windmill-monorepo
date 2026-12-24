use std::collections::BTreeSet;
use std::sync::Arc;

use domain::commands::close_stale_workouts::close_stale_workouts;
use domain::commands::import_workout::ImportWorkout;
use domain::ids::WorkoutId;
use domain::workout::{LoggedSet, Span};
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, Locked, OwnScope};

use crate::commands::call_args::CallArgs;
use crate::declarations::GymType;
use crate::desk::GymDesk;
use crate::log_tables::WorkoutTable;
use crate::receipts::{Receipt, ReceiptKind, ReceiptTable};
use crate::wire::WireValue;

// `gym.importSession`: a workout that is over, logged whole.
pub struct ImportSession<W, C> {
    desk: Arc<GymDesk<W, C>>,
}

impl<W, C> ImportSession<W, C> {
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
        let id = CallArgs::new(call.args()).required("id", WireValue::text)?;
        self.desk.find_receipt(call.intent().caller(), ReceiptKind::Import, id, own).await
    }

    // The same request again answers with what of it still stands.
    pub async fn replay<T, L>(
        &self,
        call: &CommandCall<'_>,
        receipt: Receipt,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError>
    where
        L: Locked<T>,
        W: WorkoutTable<T>,
    {
        let args = CallArgs::new(call.args());
        let id = args.required("id", WireValue::workout_id)?;
        if !receipt.answers(&Receipt::import(&id, call.sent_args())) {
            return Err(self.desk.repeat_differs());
        }

        let mut set_ids = Vec::new();
        for set in args.list("sets")? {
            set_ids.push(set.required("id", WireValue::text)?);
        }

        let mut rows = self.desk.rows(call.intent().scope());
        self.desk.find_open(call.intent().caller(), &mut rows, locked).await?;
        rows.find(GymType::Workout, &BTreeSet::from([id.as_str()]), locked).await?;
        rows.find(GymType::Set, &set_ids.iter().copied().collect(), locked).await?;

        let changes = close_stale_workouts(&rows.open_workouts()?, self.desk.now(call));

        let mut writes = self.desk.deltas().standing(GymType::Workout, &[id.as_str()], &rows);
        writes.extend(self.desk.deltas().standing(GymType::Set, &set_ids, &rows));
        Ok(self.desk.answer_with(call, &changes, writes, &rows))
    }

    pub async fn run<T, L>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError>
    where
        L: Locked<T>,
        W: WorkoutTable<T>,
        C: ReceiptTable<T>,
    {
        let args = CallArgs::new(call.args());
        let id = args.required("id", WireValue::workout_id)?;
        let started_at = args.required("startedAt", WireValue::instant)?;
        let finished_at = args.required("finishedAt", WireValue::instant)?;
        let span = Span::new(started_at, finished_at);
        let routine = args.optional("routineId", WireValue::text)?;
        let sets = args.list("sets")?;
        let sets = sets.iter().map(|set| self.set(&id, set)).collect::<Result<Vec<_>, _>>()?;

        let mut rows = self.desk.rows(call.intent().scope());
        self.desk.find_open(call.intent().caller(), &mut rows, locked).await?;
        self.desk.find_crossed(call.intent().caller(), span, &id, &mut rows, locked).await?;
        rows.find_claimed(GymType::Workout, id.as_str(), locked).await?;
        rows.find(GymType::Routine, &routine.into_iter().collect(), locked).await?;

        let held = rows.named(id.as_str())?;
        let routine = routine.map(|id| rows.named(id)).transpose()?;
        let changes = ImportWorkout::new(id.clone(), span, routine, sets)
            .run(
                &held,
                &rows.open_workouts()?,
                &rows.finished_workouts()?,
                self.desk.now(call),
            )
            .map_err(|refusal| self.desk.refused(refusal))?;

        let receipt = Receipt::import(&id, call.sent_args());
        self.desk.add_receipt(call.intent().caller(), receipt, locked).await?;
        Ok(self.desk.answer(call, &changes, &rows))
    }

    pub fn set(&self, workout: &WorkoutId, set: &CallArgs<'_>) -> Result<LoggedSet, RuleError> {
        let logged = LoggedSet::new(
            set.required("id", WireValue::set_id)?,
            workout.clone(),
            set.required("exerciseId", WireValue::movement_id)?,
            set.required("weightKg", WireValue::load)?,
            set.required("reps", WireValue::reps)?,
            set.required("completedAt", WireValue::instant)?,
        );
        match set.optional("note", WireValue::text)? {
            Some(note) => Ok(logged.with_note(note.to_owned())),
            None => Ok(logged),
        }
    }
}
