use device_ai::ids::CallId;
use device_kit::draft::Draft;
use product_roadmap::ids::{MessageId, ReplicaId, StepId, TreeId};
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::added_subtasks::AddedSubtasks;
use crate::acts::change_step::ChangeStep;
use crate::acts::create_step::CreateStep;
use crate::acts::link_steps::LinkSteps;
use crate::acts::mark_step::MarkStep;
use crate::coach::ability::WriteAbility;
use crate::coach::coach_write::{CoachWrite, StepWrite};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::facts::{CallFacts, ReceiptFacts};
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::running_mark::{CoachRun, RestOfWrite, RunningMark};
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing::StandingRoadmaps;
use crate::coach::standing_reading::StandingReading;
use crate::coach::turn_reads::TurnReads;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// Why a write of Coach's is not made: the turn takes none any more, or the call itself is refused.
#[derive(Clone, PartialEq, Eq)]
pub enum RunRefusal {
    Record(RecordRefusal),
    Call(CoachRefusal),
}

// A write that stands. One found standing already was made by this same call, and what it wrote is not said again.
#[derive(Clone)]
pub struct StandingRun {
    run: CoachRun,
    write: Option<CoachWrite>,
}

impl StandingRun {
    pub fn run(&self) -> &CoachRun {
        &self.run
    }

    pub fn write(&self) -> Option<&CoachWrite> {
        self.write.as_ref()
    }
}

// The call that asks for a write: the round it came in, its own id, and what it says.
#[derive(Clone)]
pub struct AskedWrite {
    asked_in: CallId,
    call: String,
    ability: WriteAbility,
    input: Json,
}

impl AskedWrite {
    pub fn new(asked_in: CallId, call: String, ability: WriteAbility, input: Json) -> AskedWrite {
        AskedWrite {
            asked_in,
            call,
            ability,
            input,
        }
    }

    pub fn asked_in(&self) -> &CallId {
        &self.asked_in
    }

    pub fn call(&self) -> &str {
        &self.call
    }

    pub fn input(&self) -> &Json {
        &self.input
    }

    pub fn ability(&self) -> WriteAbility {
        self.ability
    }
}

// One write of Coach's, judged and made in one turn of the store. The phone's row of the turn takes the call's name in the same commit, so a call that was made is known by it for good and is never made twice.
#[derive(Clone)]
pub struct RunWrite {
    message: MessageId,
    asked: AskedWrite,
    about: Option<TreeId>,
    reading: StandingReading,
    reads: TurnReads,
}

// The step a write is of, what of it is written with the run, and what is left for a commit of its own.
struct ActedWrite {
    step: StepId,
    written: Option<(RoadmapScope, Draft)>,
    rest: Option<RestOfWrite>,
}

impl ActedWrite {
    fn new(
        step: StepId,
        written: Option<(RoadmapScope, Draft)>,
        rest: Option<RestOfWrite>,
    ) -> ActedWrite {
        ActedWrite {
            step,
            written,
            rest,
        }
    }
}

impl RunWrite {
    pub fn new(
        message: MessageId,
        asked: AskedWrite,
        about: Option<TreeId>,
        reading: StandingReading,
        reads: TurnReads,
    ) -> RunWrite {
        RunWrite {
            message,
            asked,
            about,
            reading,
            reads,
        }
    }

    // What a person's own act writes for it, the step it is about, and what is left where the records of two scopes change.
    fn acted(
        write: &CoachWrite,
        standing: &StandingRoadmaps,
        desk: &mut WritingDesk<'_, '_>,
    ) -> Result<ActedWrite, ActError> {
        let tree = write.tree();

        match write.write() {
            StepWrite::Mark(step, mark) => {
                let act = MarkStep::new(tree, step.clone(), *mark);
                Ok(ActedWrite::new(
                    step.clone(),
                    act.decide(desk)?.into_parts().1,
                    None,
                ))
            }
            StepWrite::Link(link) => {
                let act = LinkSteps::new(tree, link.clone(), true);
                Ok(ActedWrite::new(
                    link.to().clone(),
                    act.decide(desk)?.into_parts().1,
                    None,
                ))
            }
            StepWrite::Create {
                words,
                prerequisites,
            } => {
                let act = CreateStep::new(tree, words.clone(), prerequisites.clone());
                let (step, written, _) = act.decide(desk)?.into_parts();
                Ok(ActedWrite::new(step, written, None))
            }
            StepWrite::Change {
                step,
                words,
                subtasks,
            } => {
                let act = ChangeStep::new(tree, step.clone(), words.clone());
                let written = act.decide(desk)?.into_parts().1;
                if subtasks.is_empty() {
                    return Ok(ActedWrite::new(step.clone(), written, None));
                }

                let added = AddedSubtasks::minted(tree, step.clone(), subtasks, desk)?;
                if written.is_none() {
                    let last = RoadmapReading::new(desk.store())?.last_subtask(tree)?;
                    let written = (RoadmapScope::Overlay(tree), added.draft(last.as_ref()));
                    return Ok(ActedWrite::new(step.clone(), Some(written), None));
                }

                let held = standing.account().roadmap(tree).and_then(|held| held.step(step));
                let held = held.zip(standing.copy(tree));
                let over = held.map(|(held, copy)| {
                    let changed = words.applied(held.clone());
                    RestOfWrite::digest(&changed, copy.workspaces().step(step).subtasks())
                });
                let rest = over.map(|over| RestOfWrite::new(added, over));
                Ok(ActedWrite::new(step.clone(), written, rest))
            }
        }
    }
}

impl RoadmapAct for RunWrite {
    type Made = Result<StandingRun, RunRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let refused = |refusal| Ok(Decision::new(Err(refusal), None));
        let replica = ReplicaId::new(desk.head().replica().as_str());
        let mut reading = RoadmapReading::new(desk.store())?;
        let turn = CoachReading::new(&mut reading).turn_message(&self.message, replica)?;
        if let Err(refusal) = turn.coach() {
            return refused(RunRefusal::Record(refusal));
        }
        let Some(mark) = turn.mark().filter(|_| turn.is_ours()) else {
            return refused(RunRefusal::Record(RecordRefusal::Final(self.message)));
        };
        if let Some(run) = mark.run(&self.asked.asked_in, &self.asked.call) {
            let run = run.clone();
            return Ok(Decision::new(Ok(StandingRun { run, write: None }), None));
        }

        let standing = self.reading.standing(&mut reading)?;
        let ability = self.asked.ability;
        let write = ability.answer(&self.asked.input, &standing, self.about, &self.reads);
        let write = match write {
            Ok(write) => write,
            Err(refusal) => return refused(RunRefusal::Call(refusal)),
        };
        let acted = match RunWrite::acted(&write, &standing, desk) {
            Ok(acted) => acted,
            Err(ActError::Refused(refusal)) => {
                let refusal = CoachRefusal::new(RefusalCode::from(&refusal));
                return refused(RunRefusal::Call(refusal));
            }
            Err(error @ (ActError::Turn(_) | ActError::Unreadable(_))) => return Err(error),
        };
        let ActedWrite {
            step,
            written,
            rest,
        } = acted;
        let Some((scope, draft)) = written else {
            let refusal = CoachRefusal::new(RefusalCode::NoChange);
            return refused(RunRefusal::Call(refusal));
        };

        let facts = CallFacts::call(ability.name(), &self.asked.input, CallFacts::DONE);
        let receipt = ReceiptFacts::new(ability.name(), &write, &step, &standing);
        let receipt = match (&rest, write.write()) {
            (None, StepWrite::Change { subtasks, .. }) => receipt.with_items(subtasks),
            (_, _) => receipt,
        };
        let run = CoachRun::new(&self.asked.asked_in, &self.asked.call, step, facts, receipt);
        let run = match rest {
            Some(rest) => run.with_rest(rest),
            None => run,
        };
        let mark = mark.with_run(run.clone());
        let draft = draft.with_device_row(&RunningMark::key(&self.message), Some(mark.row()));
        let made = StandingRun {
            run,
            write: Some(write),
        };
        Ok(Decision::new(Ok(made), Some((scope, draft))))
    }
}
