use actions::propose_routine::ProposeRoutineAction;
use actions::read_proposal::ReadProposalAction;
use actions::reads::Reads;
use actions::writes::Writes;
use domain::commands::propose_routine::{ProposeRoutine, RoutineAsk};
use domain::ids::{RoutineId, RoutineProposalId};
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::ProposedOut;

// `propose_routine_removal`: a day of the program that could go, put in front of the person to apply.
pub struct ProposeRoutineRemoval {
    id: RoutineProposalId,
    routine: RoutineId,
    summary: Option<String>,
}

impl ToolCall for ProposeRoutineRemoval {
    type Out = ProposedOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_list_routines",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let summary = arguments.optional_string("summary", None)?;

        Ok(Self {
            id: arguments.required_id("id", RoutineProposalId::new)?,
            routine: arguments.required_id("routineId", RoutineId::new)?,
            summary: summary.map(str::to_owned),
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<ProposedOut, Refusal> {
        let propose = ProposeRoutine::new(
            self.id.clone(),
            self.routine,
            RoutineAsk::Remove,
            self.summary.as_deref(),
            gym.source().clone(),
        )?;
        gym.write(ProposeRoutineAction::new(propose)).await?;

        let read = gym.read(ReadProposalAction::new(self.id)).await?;
        Ok(ProposedOut::new(&read, gym.origin()))
    }
}
