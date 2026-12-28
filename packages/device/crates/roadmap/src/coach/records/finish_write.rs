use device_ai::ids::CallId;
use device_kit::draft::Draft;
use product_roadmap::ids::{MessageId, ReplicaId};
use product_roadmap::records::Life;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::running_mark::{CoachRun, RestOfWrite, RunStage, RunningMark};
use crate::coach::refusal::RefusalCode;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// The subtasks a write left when its words were written. They are added only over the step as those words left it: what a person did to it since is theirs, and then the row says only that they are missing. The write is this phone's, so it is finished for a turn that is not any more, too.
#[derive(Clone)]
pub struct FinishWrite {
    message: MessageId,
    asked_in: CallId,
    call: String,
}

impl FinishWrite {
    pub fn new(message: MessageId, asked_in: CallId, call: String) -> FinishWrite {
        FinishWrite {
            message,
            asked_in,
            call,
        }
    }

    // The part that is left, or the code of why it is not to be written.
    fn left(
        rest: &RestOfWrite,
        reading: &mut RoadmapReading<'_, '_, '_>,
    ) -> Result<Result<Draft, RefusalCode>, ActError> {
        let added = rest.added();
        let is_listed = reading.listed(added.tree())?.is_some_and(|tree| tree.present());
        if !is_listed {
            return Ok(Err(RefusalCode::UnknownRoadmap));
        }
        let step = reading.step(added.tree(), added.step())?;
        let Some(step) = step.step().filter(|step| step.present()) else {
            return Ok(Err(RefusalCode::UnknownStep));
        };
        let workspaces = reading.workspaces(added.tree())?;
        let subtasks = workspaces.step(added.step()).subtasks();
        if RestOfWrite::digest(step, subtasks) != rest.over() {
            return Ok(Err(RefusalCode::RoadmapChanged));
        }

        let last = reading.last_subtask(added.tree())?;
        Ok(Ok(added.draft(last.as_ref())))
    }
}

impl RoadmapAct for FinishWrite {
    type Made = Result<CoachRun, RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let replica = ReplicaId::new(desk.head().replica().as_str());
        let mut reading = RoadmapReading::new(desk.store())?;
        let turn = CoachReading::new(&mut reading).turn_message(&self.message, replica)?;
        let mark = turn.mark();
        let run = mark.as_ref().and_then(|mark| mark.run(&self.asked_in, &self.call).cloned());
        let Some((mark, run)) = mark.zip(run) else {
            let refusal = RecordRefusal::GoneMessage(self.message);
            return Ok(Decision::new(Err(refusal), None));
        };
        let RunStage::Rest(rest) = run.stage() else {
            return Ok(Decision::new(Ok(run), None));
        };

        let tree = rest.added().tree();
        let (run, scope, draft) = match FinishWrite::left(rest, &mut reading)? {
            Ok(draft) => (run.finished(), RoadmapScope::Overlay(tree), draft),
            Err(code) => (run.cut_short(code), RoadmapScope::Account, Draft::new()),
        };
        let mark = mark.with_run(run.clone());
        let draft = draft.with_device_row(&RunningMark::key(&self.message), Some(mark.row()));
        Ok(Decision::new(Ok(run), Some((scope, draft))))
    }
}
