use std::collections::BTreeSet;
use std::sync::Arc;

use product_gym::changes::{Changes, SetCorrection};
use product_gym::commands::correct_workout::{CorrectWorkout, CorrectedSet};
use product_gym::errors::RecordRef;
use product_gym::workout::{Span, Workout};
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, Locked, OwnScope};

use crate::commands::call_args::CallArgs;
use crate::declarations::{GymLink, GymType};
use crate::desk::GymDesk;
use crate::log_tables::WorkoutTable;
use crate::receipts::{Receipt, ReceiptKind, ReceiptTable};
use crate::wire::WireValue;

// `gym.correctSession`: a finished workout as the lifter says it went.
pub struct CorrectSession<W, C> {
    desk: Arc<GymDesk<W, C>>,
}

impl<W, C> CorrectSession<W, C> {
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
        let request = CallArgs::new(call.args()).required("requestId", WireValue::text)?;
        self.desk
            .find_receipt(
                call.intent().caller(),
                ReceiptKind::Correction,
                request,
                own,
            )
            .await
    }

    // A workout that is gone says so before its receipt is asked.
    pub async fn replay<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        receipt: Receipt,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let args = CallArgs::new(call.args());
        let id = args.required("sessionId", WireValue::workout_id)?;
        let request = args.required("requestId", WireValue::text)?;
        let mut set_ids = Vec::new();
        for set in args.list("sets")? {
            set_ids.push(set.required("id", WireValue::text)?);
        }

        let mut rows = self.desk.rows(call.intent().scope());
        rows.find(GymType::Workout, &BTreeSet::from([id.as_str()]), locked).await?;
        rows.named::<Workout>(id.as_str())?
            .standing(RecordRef::Workout(id.clone()))
            .map_err(|refusal| self.desk.refused(refusal))?;
        if !receipt.answers(&Receipt::correction(request, &id, call.sent_args())) {
            return Err(self.desk.repeat_differs());
        }
        rows.find(GymType::Set, &set_ids.iter().copied().collect(), locked).await?;

        let mut writes = self.desk.deltas().standing(GymType::Workout, &[id.as_str()], &rows);
        writes.extend(self.desk.deltas().standing(GymType::Set, &set_ids, &rows));
        Ok(self.desk.answer_with(call, &Changes::default(), writes, &rows))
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
        let id = args.required("sessionId", WireValue::workout_id)?;
        let request = args.required("requestId", WireValue::text)?;
        let started_at = args.required("startedAt", WireValue::instant)?;
        let finished_at = args.required("finishedAt", WireValue::instant)?;
        let span = Span::new(started_at, finished_at);
        let name = args.optional("routineName", WireValue::text)?.map(str::to_owned);
        let keeps_other_sets = args.optional("preserveOtherSets", WireValue::flag)?;
        let sets = args.list("sets")?;
        let sets = sets.iter().map(|set| self.set(set)).collect::<Result<Vec<_>, _>>()?;

        let mut rows = self.desk.rows(call.intent().scope());
        self.desk.find_crossed(call.intent().caller(), span, &id, &mut rows, locked).await?;
        let ids = BTreeSet::from([id.as_str()]);
        rows.find(GymType::Workout, &ids, locked).await?;
        rows.find_linked(GymLink::SetWorkout, &ids, locked).await?;

        let held = rows.logged_workout(&id)?;
        let keeps_other_sets = keeps_other_sets.unwrap_or(false);
        let changes = CorrectWorkout::new(id.clone(), span, name, sets, keeps_other_sets)
            .run(&held, &rows.finished_workouts()?, self.desk.now(call))
            .map_err(|refusal| self.desk.refused(refusal))?;

        let receipt = Receipt::correction(request, &id, call.sent_args());
        self.desk.add_receipt(call.intent().caller(), receipt, locked).await?;
        Ok(self.desk.answer(call, &changes, &rows))
    }

    pub fn set(&self, set: &CallArgs<'_>) -> Result<CorrectedSet, RuleError> {
        let correction = SetCorrection::new(
            set.required("id", WireValue::set_id)?,
            set.required("setNumber", WireValue::set_number)?,
            set.required("weightKg", WireValue::load)?,
            set.required("reps", WireValue::reps)?,
            set.optional("note", WireValue::text)?.map(str::to_owned),
            set.required("completedAt", WireValue::instant)?,
        );
        let movement = set.required("exerciseId", WireValue::movement_id)?;
        Ok(CorrectedSet::new(movement, correction))
    }
}
