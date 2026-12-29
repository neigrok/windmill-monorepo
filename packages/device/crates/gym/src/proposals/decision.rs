use device_kit::draft::{Draft, RecordWrite};
use product_gym::ids::{RoutineProposalId, WorkoutProposalId};
use product_gym::proposal::{Outdated, Verdict};
use product_gym::time::EpochMillis;
use sync_core::id::RecordId;
use sync_core::json::{Json, ObjectBuilder};

use crate::records::{GymScope, Instant};

// Which proposal a person decides on, by what it would change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposalName {
    Routine(RoutineProposalId),
    Workout(WorkoutProposalId),
}

impl ProposalName {
    pub fn type_name(&self) -> &'static str {
        match self {
            ProposalName::Routine(_) => GymScope::ROUTINE_PROPOSAL,
            ProposalName::Workout(_) => GymScope::WORKOUT_PROPOSAL,
        }
    }

    pub fn text(&self) -> &str {
        match self {
            ProposalName::Routine(id) => id.as_str(),
            ProposalName::Workout(id) => id.as_str(),
        }
    }
}

// Where a proposal stands with the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProposalStanding {
    Waiting,
    Decided(Verdict),
    // It can no longer be applied, and why.
    Outdated(Outdated),
}

// What a person said to a proposal, and when. Nobody else says it: an ability of Coach's makes a proposal and settles none.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    proposal: ProposalName,
    verdict: Verdict,
    at: EpochMillis,
}

impl Decision {
    pub fn new(proposal: ProposalName, verdict: Verdict, at: EpochMillis) -> Decision {
        Decision {
            proposal,
            verdict,
            at,
        }
    }

    pub fn proposal(&self) -> &ProposalName {
        &self.proposal
    }

    pub fn verdict(&self) -> Verdict {
        self.verdict
    }

    // The account settles it by its own rules, and what it leaves of the records is predicted beside.
    pub fn call(&self) -> Draft {
        let command = match (&self.proposal, self.verdict) {
            (ProposalName::Routine(_), Verdict::Apply) => "gym.applyProposal",
            (ProposalName::Routine(_), Verdict::Dismiss) => "gym.dismissProposal",
            (ProposalName::Workout(_), Verdict::Apply) => "gym.applyWorkoutProposal",
            (ProposalName::Workout(_), Verdict::Dismiss) => "gym.dismissWorkoutProposal",
        };
        let args = ObjectBuilder::new().str("proposalId", self.proposal.text());

        Draft::new().calling(command, args.object())
    }

    pub fn settled(&self) -> RecordWrite {
        let state = match self.verdict {
            Verdict::Apply => "applied",
            Verdict::Dismiss => "dismissed",
        };
        let id = RecordId::named(self.proposal.text());

        RecordWrite::update(self.proposal.type_name(), id)
            .with_value("state", Json::String(state.into()))
            .with_value("settledAt", Instant::written(self.at))
    }
}
