use std::collections::BTreeMap;

use device_kit::draft::{Draft, RecordWrite};
use product_gym::addresses::AppOrigin;
use product_gym::coach::CreatedKind;
use product_gym::commands::propose_routine::{ProposeRoutine as NewProposal, RoutineAsk};
use product_gym::errors::{RecordRef, Refusal};
use product_gym::ids::{MovementId, RoutineId, RoutineProposalId};
use product_gym::intent::Named;
use product_gym::proposal::{Door, ProposalSource, RoutineProposal};
use product_gym::routine::Routine;
use product_gym::values::Revision;
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::proposals::ProposalDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;
use crate::records::{DiffLines, GymScope, StoredRecord};

// What Coach would make of a routine, or its removal, for the person to apply. The proposal that stands under the call's id is the call's own, whatever became of it.
pub struct ProposeRoutine {
    asked: NewProposal,
}

impl ProposeRoutine {
    pub fn change(input: CallInput<'_>) -> Result<ProposeRoutine, CoachRefusal> {
        let name = input.name()?;
        let summary = input.summary()?;
        let ask = RoutineAsk::revise(name, input.lines()?, input.removes()?);

        ProposeRoutine::new(input, summary, ask.map_err(|_| CoachRefusal::Refused)?)
    }

    pub fn removal(input: CallInput<'_>) -> Result<ProposeRoutine, CoachRefusal> {
        ProposeRoutine::new(input, input.summary()?, RoutineAsk::Remove)
    }

    fn new(
        input: CallInput<'_>,
        summary: Option<&str>,
        ask: RoutineAsk,
    ) -> Result<ProposeRoutine, CoachRefusal> {
        let id = RoutineProposalId::new(input.text("id")?);
        let routine = RoutineId::new(input.text("routineId")?);
        let source = ProposalSource::new(Door::Ask, None, None, None);

        let asked = NewProposal::new(
            id.map_err(|_| CoachRefusal::InvalidArguments)?,
            routine.map_err(|_| CoachRefusal::Refused)?,
            ask,
            summary,
            source,
        );
        Ok(ProposeRoutine {
            asked: asked.map_err(|_| CoachRefusal::Refused)?,
        })
    }

    pub fn answer(
        &self,
        gym: &StandingGym<'_>,
        app: &AppOrigin,
    ) -> Result<CoachAnswer, Unanswered> {
        let id = self.asked.id();
        let routines = gym.routines()?;
        let routine = routines.iter().find(|routine| routine.id() == self.asked.routine());

        let mut logged: BTreeMap<MovementId, usize> = BTreeMap::new();
        for noted in gym.log()?.workouts().iter().flat_map(|workout| workout.sets()) {
            *logged.entry(noted.set().movement().clone()).or_default() += 1;
        }
        let told =
            |proposed: &RoutineProposal| ProposalDocument::routine(proposed, routine, &logged, app);

        let held = gym.made(
            GymScope::ROUTINE_PROPOSAL,
            id.as_str(),
            StoredRecord::routine_proposal,
        )?;
        if let Named::Alive(standing) = &held {
            return Ok(CoachAnswer::new(told(standing)));
        }

        let Some(routine) = routine else {
            let named = RecordRef::Routine(self.asked.routine().clone());
            return Err(Refusal::UnknownRecord(named).into());
        };
        // One the account has not counted yet is at its first revision.
        let revision = routine.revision().unwrap_or(Revision::FIRST);
        let numbered: Named<Routine> = Named::Alive(routine.clone().with_revision(revision));
        let proposed = self.asked.run(&held, &numbered, &gym.movements()?, gym.now())?;
        let answer = CoachAnswer::new(told(&proposed));
        Ok(answer.with_made(
            CreatedKind::RoutineProposal,
            id.as_str(),
            ProposeRoutine::draft(&proposed),
        ))
    }

    // It fails where the routine reads otherwise by the time the account takes it.
    fn draft(proposed: &RoutineProposal) -> Draft {
        let proposal = proposed.proposal();
        let text = |text: &str| Json::String(text.into());

        let id = RecordId::named(proposed.id().as_str());
        let write = RecordWrite::create(GymScope::ROUTINE_PROPOSAL, id)
            .with_value("routineId", text(proposed.routine().as_str()))
            .with_value("intent", text(proposed.intent().name()))
            .with_value("proposedName", text(proposed.name().as_str()))
            .with_value("summary", text(proposal.summary()))
            .with_value("changes", DiffLines::written(proposal.changes()))
            .with_value("door", text(proposal.source().door().name()))
            .with_value("connection", text(""))
            .with_value("agent", text(""));

        let routine = RecordId::named(proposed.routine().as_str());
        Draft::new().guarding(GymScope::ROUTINE, &routine, &["entries", "name"]).with(write)
    }
}
