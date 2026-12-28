use device_kit::draft::{Draft, RecordWrite};
use product_gym::errors::RecordRef;
use product_gym::proposal::{Outdated, ProposalState, RoutineIntent, RoutineProposal, Verdict};
use product_gym::routine::Routine;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;

use crate::catalogue::Catalogue;
use crate::errors::Refused;
use crate::proposals::decision::{Decision, ProposalStanding};
use crate::proposals::lines::ProposedLines;
use crate::records::{GymScope, PlanLines};

// A change to a routine beside the routine: as this phone stores it, whether it is in sight, and as the account confirmed it.
#[derive(Clone, Debug, PartialEq)]
pub struct StandingRoutineProposal {
    proposed: RoutineProposal,
    routine: Option<Routine>,
    is_in_sight: bool,
    confirmed: Option<Routine>,
    // Why this phone, with no account to say so, set it aside itself.
    overtaken: Option<Outdated>,
    is_signed_out: bool,
}

impl StandingRoutineProposal {
    pub fn new(proposed: RoutineProposal, routine: Option<Routine>) -> StandingRoutineProposal {
        let is_in_sight = routine.is_some();

        StandingRoutineProposal {
            proposed,
            routine,
            is_in_sight,
            confirmed: None,
            overtaken: None,
            is_signed_out: false,
        }
    }

    pub fn with_sight(self, is_in_sight: bool) -> StandingRoutineProposal {
        StandingRoutineProposal {
            is_in_sight,
            ..self
        }
    }

    pub fn with_confirmed(self, confirmed: Option<Routine>) -> StandingRoutineProposal {
        StandingRoutineProposal { confirmed, ..self }
    }

    pub fn signed_out(self, overtaken: Option<Outdated>) -> StandingRoutineProposal {
        StandingRoutineProposal {
            overtaken,
            is_signed_out: true,
            ..self
        }
    }

    pub fn proposed(&self) -> &RoutineProposal {
        &self.proposed
    }

    pub fn routine(&self) -> Option<&Routine> {
        self.routine.as_ref()
    }

    pub fn standing(&self) -> ProposalStanding {
        match self.proposed.proposal().state() {
            ProposalState::Applied => ProposalStanding::Decided(Verdict::Apply),
            ProposalState::Dismissed => ProposalStanding::Decided(Verdict::Dismiss),
            ProposalState::Superseded { by: Some(_) } => {
                ProposalStanding::Outdated(Outdated::Replaced)
            }
            ProposalState::Superseded { by: None } => {
                let reason = self.proposed.superseded_reason(self.routine());
                ProposalStanding::Outdated(reason)
            }
            ProposalState::Pending => match self.overtaken {
                Some(reason) => ProposalStanding::Outdated(reason),
                None if self.is_moved() || !self.is_in_sight => {
                    ProposalStanding::Outdated(Outdated::RoutineChanged)
                }
                None => ProposalStanding::Waiting,
            },
        }
    }

    // None where it was decided so before. Applying asks more than turning down: the routine must stand as the proposal found it.
    pub fn draft(
        &self,
        decision: &Decision,
        catalogue: &Catalogue,
    ) -> Result<Option<Draft>, Refused> {
        match self.proposed.proposal().state() {
            ProposalState::Applied | ProposalState::Dismissed => {
                return match self.standing() {
                    ProposalStanding::Decided(said) if said != decision.verdict() => {
                        Err(Refused::ProposalSettled(said))
                    }
                    ProposalStanding::Decided(_)
                    | ProposalStanding::Waiting
                    | ProposalStanding::Outdated(_) => Ok(None),
                };
            }
            ProposalState::Superseded { by: Some(_) } => {
                return Err(Refused::ProposalOutdated(Outdated::Replaced));
            }
            // Only the account can say why, so it is asked.
            ProposalState::Superseded { by: None } => {
                let revision = self.routine().and_then(Routine::revision);
                let base_revision = self.proposed.proposal().base_revision();
                if revision.is_none() || base_revision.is_none() {
                    return Ok(Some(decision.call()));
                }

                let reason = self.proposed.superseded_reason(self.routine());
                return Err(Refused::ProposalOutdated(reason));
            }
            ProposalState::Pending => {}
        }
        if let Some(reason) = self.overtaken {
            return Err(Refused::ProposalOutdated(reason));
        }

        let settled = self.kept_base(decision.settled());
        match decision.verdict() {
            Verdict::Apply => {
                self.refuse_apply(catalogue)?;
                let draft = decision.call().predicting(settled).predicting(self.applied());
                Ok(Some(draft))
            }
            Verdict::Dismiss => Ok(Some(decision.call().predicting(settled))),
        }
    }

    fn refuse_apply(&self, catalogue: &Catalogue) -> Result<(), Refused> {
        if self.is_moved() {
            return Err(Refused::ProposalOutdated(Outdated::RoutineChanged));
        }
        if !self.is_in_sight {
            let routine = RecordRef::Routine(self.proposed.routine().clone());
            return Err(Refused::Gone(routine));
        }

        ProposedLines::new(self.proposed.proposal().changes()).refuse_loads(catalogue)
    }

    // The account counted a new revision, or this phone holds a name or lines that the account will count before it reads the decision.
    fn is_moved(&self) -> bool {
        let Some(routine) = self.routine() else {
            return false;
        };

        let base_revision = self.proposed.proposal().base_revision();
        let is_past_base = base_revision.is_some()
            && routine.revision().is_some()
            && routine.revision() != base_revision;
        let is_unconfirmed = self.confirmed.as_ref().is_some_and(|confirmed| {
            routine.name() != confirmed.name() || routine.entries() != confirmed.entries()
        });
        is_past_base || is_unconfirmed
    }

    // What the account keeps with a proposal as it lands, this phone keeps with the decision while it has no account.
    fn kept_base(&self, settled: RecordWrite) -> RecordWrite {
        let Some(routine) = self.routine().filter(|_| self.is_signed_out) else {
            return settled;
        };

        let counted = self.proposed.proposal().change_count();
        let count = counted.unwrap_or_else(|| self.proposed.change_count_over(routine));
        settled
            .with_value("baseName", Json::String(routine.name().as_str().into()))
            .with_value("changeCount", Json::Number(Number::count(u64::from(count))))
    }

    fn applied(&self) -> RecordWrite {
        let id = RecordId::named(self.proposed.routine().as_str());

        match self.proposed.intent() {
            RoutineIntent::Remove => RecordWrite::delete(GymScope::ROUTINE, id),
            RoutineIntent::Revise => {
                let name = Json::String(self.proposed.name().as_str().into());
                let document = self.proposed.proposal().changes().document();
                RecordWrite::update(GymScope::ROUTINE, id)
                    .with_value("name", name)
                    .with_value("entries", PlanLines::written(&document))
            }
        }
    }
}
