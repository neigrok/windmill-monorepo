use device_kit::draft::{Draft, RecordWrite};
use product_gym::coach::CreatedKind;
use product_gym::commands::propose_workout::ProposeWorkout;
use product_gym::ids::{WorkoutId, WorkoutProposalId};
use product_gym::intent::Named;
use product_gym::proposal::{Door, ProposalSource, WorkoutProposal};
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::proposals::ProposalDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;
use crate::records::{DiffLines, GymScope, StoredRecord};

// What Coach would make of the plan of the open workout, for the person to apply on its card. The proposal that stands under the call's id is the call's own.
pub struct ProposeWorkoutChange {
    asked: ProposeWorkout,
}

impl ProposeWorkoutChange {
    pub fn new(input: CallInput<'_>) -> Result<ProposeWorkoutChange, CoachRefusal> {
        let summary = input.summary()?;
        let lines = input.lines()?;
        let removes = input.removes()?;

        let id = WorkoutProposalId::new(input.text("id")?);
        let workout = WorkoutId::new(input.text("sessionId")?);
        let source = ProposalSource::new(Door::Ask, None, None, None);

        let asked = ProposeWorkout::new(
            id.map_err(|_| CoachRefusal::InvalidArguments)?,
            workout.map_err(|_| CoachRefusal::Refused)?,
            lines,
            removes,
            summary,
            source,
        );
        Ok(ProposeWorkoutChange {
            asked: asked.map_err(|_| CoachRefusal::Refused)?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let id = self.asked.id().as_str();
        let workout = gym.workout(self.asked.workout())?;
        let held = gym.made(
            GymScope::WORKOUT_PROPOSAL,
            id,
            StoredRecord::workout_proposal,
        )?;
        if let Named::Alive(standing) = &held {
            let told = ProposalDocument::workout(standing, workout.alive());
            return Ok(CoachAnswer::new(told));
        }

        let proposed = self.asked.run(&held, &workout, &gym.movements()?, gym.now())?;
        let answer = CoachAnswer::new(ProposalDocument::workout(&proposed, workout.alive()));
        Ok(answer.with_made(
            CreatedKind::WorkoutProposal,
            id,
            ProposeWorkoutChange::draft(&proposed),
        ))
    }

    // It fails where the plan reads otherwise by the time the account takes it.
    fn draft(proposed: &WorkoutProposal) -> Draft {
        let proposal = proposed.proposal();
        let text = |text: &str| Json::String(text.into());

        let id = RecordId::named(proposed.id().as_str());
        let write = RecordWrite::create(GymScope::WORKOUT_PROPOSAL, id)
            .with_value("sessionId", text(proposed.workout().as_str()))
            .with_value("summary", text(proposal.summary()))
            .with_value("changes", DiffLines::written(proposal.changes()))
            .with_value("door", text(proposal.source().door().name()))
            .with_value("connection", text(""))
            .with_value("agent", text(""));

        let workout = RecordId::named(proposed.workout().as_str());
        Draft::new().guarding(GymScope::WORKOUT, &workout, &["plan"]).with(write)
    }
}
