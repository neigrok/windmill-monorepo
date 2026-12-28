use device_kit::draft::{Draft, RecordWrite};
use product_gym::errors::RecordRef;
use product_gym::ids::MovementId;
use product_gym::plan::Plan;
use product_gym::proposal::{Diff, Outdated, ProposalState, Verdict, WorkoutProposal};
use product_gym::time::EpochMillis;
use product_gym::workout::LoggedWorkout;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;

use crate::catalogue::Catalogue;
use crate::errors::Refused;
use crate::proposals::decision::{Decision, ProposalStanding};
use crate::proposals::lines::ProposedLines;
use crate::records::{GymScope, PlanLines};

// A change to the plan of a workout beside the workout as this phone stores it at a moment, and whether it is in sight.
#[derive(Clone, Debug, PartialEq)]
pub struct StandingWorkoutProposal {
    proposed: WorkoutProposal,
    workout: Option<LoggedWorkout>,
    is_in_sight: bool,
    now: EpochMillis,
    // Why this phone, with no account to say so, set it aside itself.
    overtaken: Option<Outdated>,
    is_signed_out: bool,
}

impl StandingWorkoutProposal {
    pub fn new(
        proposed: WorkoutProposal,
        workout: Option<LoggedWorkout>,
        is_in_sight: bool,
        now: EpochMillis,
    ) -> StandingWorkoutProposal {
        StandingWorkoutProposal {
            proposed,
            workout,
            is_in_sight,
            now,
            overtaken: None,
            is_signed_out: false,
        }
    }

    pub fn signed_out(self, overtaken: Option<Outdated>) -> StandingWorkoutProposal {
        StandingWorkoutProposal {
            overtaken,
            is_signed_out: true,
            ..self
        }
    }

    pub fn proposed(&self) -> &WorkoutProposal {
        &self.proposed
    }

    // None where the workout is not there, or follows none.
    pub fn plan(&self) -> Option<&Plan> {
        self.workout.as_ref()?.workout().plan()
    }

    pub fn standing(&self) -> ProposalStanding {
        match self.proposed.proposal().state() {
            ProposalState::Applied => ProposalStanding::Decided(Verdict::Apply),
            ProposalState::Dismissed => ProposalStanding::Decided(Verdict::Dismiss),
            ProposalState::Superseded { by: Some(_) } => {
                ProposalStanding::Outdated(Outdated::Replaced)
            }
            ProposalState::Superseded { by: None } => {
                ProposalStanding::Outdated(Outdated::WorkoutChanged)
            }
            ProposalState::Pending => match self.outdated() {
                Some(reason) => ProposalStanding::Outdated(reason),
                None => ProposalStanding::Waiting,
            },
        }
    }

    // The movement it changes that was logged since, where that is what left it behind.
    pub fn logged_since(&self) -> Option<MovementId> {
        let ProposalStanding::Outdated(Outdated::WorkoutMoved) = self.standing() else {
            return None;
        };

        let document = self.proposed.proposal().changes().document();
        self.workout.as_ref()?.first_logged_change(&document).cloned()
    }

    // None where it was decided so before. One that waits is turned down whatever became of its workout.
    pub fn draft(
        &self,
        decision: &Decision,
        catalogue: &Catalogue,
    ) -> Result<Option<Draft>, Refused> {
        let is_pending = self.proposed.proposal().is_pending();
        let is_applying = decision.verdict() == Verdict::Apply;
        if is_pending && is_applying && !self.is_in_sight {
            let workout = RecordRef::Workout(self.proposed.workout().clone());
            return Err(Refused::Gone(workout));
        }

        match self.standing() {
            ProposalStanding::Decided(said) if said == decision.verdict() => return Ok(None),
            ProposalStanding::Decided(said) => return Err(Refused::ProposalSettled(said)),
            ProposalStanding::Outdated(reason)
                if is_applying || !is_pending || self.overtaken.is_some() =>
            {
                return Err(Refused::ProposalOutdated(reason));
            }
            ProposalStanding::Outdated(_) | ProposalStanding::Waiting => {}
        }

        match decision.verdict() {
            Verdict::Apply => self.application(decision, catalogue).map(Some),
            Verdict::Dismiss => Ok(Some(decision.call().predicting(decision.settled()))),
        }
    }

    fn application(&self, decision: &Decision, catalogue: &Catalogue) -> Result<Draft, Refused> {
        let changes = self.proposed.proposal().changes();
        ProposedLines::new(changes).refuse_loads(catalogue)?;
        let plan = self.plan().ok_or(Refused::PlanAbsent)?;

        let settled = match self.is_signed_out {
            true => {
                let count = u64::from(changes.change_count(plan.entries()));
                decision.settled().with_value("changeCount", Json::Number(Number::count(count)))
            }
            false => decision.settled(),
        };
        let applied = plan.with_entries(changes.document());
        let workout = RecordId::named(self.proposed.workout().as_str());
        let planned = RecordWrite::update(GymScope::WORKOUT, workout)
            .with_value("plan", PlanLines::written_plan(&applied));
        Ok(decision.call().predicting(settled).predicting(planned))
    }

    // Why one that waits can no longer be applied. A plan changed on this phone has no new revision yet, so its lines are compared too.
    fn outdated(&self) -> Option<Outdated> {
        if self.overtaken == Some(Outdated::Replaced) {
            return Some(Outdated::Replaced);
        }
        let Some(workout) = &self.workout else {
            return Some(Outdated::WorkoutChanged);
        };

        let proposal = self.proposed.proposal();
        let revision = proposal.base_revision().unwrap_or(workout.workout().plan_revision());
        let based = proposal.clone().with_base_revision(revision);
        let reason = self.proposed.clone().with_proposal(based).outdated(workout, self.now);
        if reason == Some(Outdated::WorkoutFinished) {
            return reason;
        }

        let changes = proposal.changes();
        let is_replanned = self
            .plan()
            .is_some_and(|plan| Diff::new(plan.entries(), &changes.document()) != *changes);
        match self.overtaken.is_some() || is_replanned {
            true => Some(Outdated::WorkoutChanged),
            false => reason,
        }
    }
}
