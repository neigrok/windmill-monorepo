use device_ai::ids::CallId;
use device_kit::draft::Draft;
use product_roadmap::ids::{MessageId, ReplicaId};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::running_mark::{CoachRun, RunStage, RunningMark};
use crate::coach::refusal::RefusalCode;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// Notes that the store did not take the subtasks a write left, so that nothing tries them again and the model is told that they are missing.
#[derive(Clone)]
pub struct CutWriteShort {
    message: MessageId,
    asked_in: CallId,
    call: String,
    code: RefusalCode,
}

impl CutWriteShort {
    pub fn new(
        message: MessageId,
        asked_in: CallId,
        call: String,
        code: RefusalCode,
    ) -> CutWriteShort {
        CutWriteShort {
            message,
            asked_in,
            call,
            code,
        }
    }
}

impl RoadmapAct for CutWriteShort {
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
        match run.stage() {
            RunStage::Whole | RunStage::Short(_) => return Ok(Decision::new(Ok(run), None)),
            RunStage::Rest(_) => {}
        }

        let run = run.cut_short(self.code);
        let mark = mark.with_run(run.clone());
        let noted =
            Draft::new().with_device_row(&RunningMark::key(&self.message), Some(mark.row()));
        Ok(Decision::new(Ok(run), Some((RoadmapScope::Account, noted))))
    }
}
