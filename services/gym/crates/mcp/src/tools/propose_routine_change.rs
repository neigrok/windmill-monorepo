use actions::propose_routine::ProposeRoutineAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::commands::propose_routine::{ProposeRoutine, RoutineAsk};
use product_gym::ids::{RoutineId, RoutineProposalId};
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::ProposedOut;

// `propose_routine_change`: a routine as it could read, put in front of the person to apply.
pub struct ProposeRoutineChange {
    id: RoutineProposalId,
    routine: RoutineId,
    ask: RoutineAsk,
    summary: Option<String>,
}

impl ToolCall for ProposeRoutineChange {
    type Out = ProposedOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_list_routines",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let id = arguments.required_id("id", RoutineProposalId::new)?;
        let routine = arguments.required_id("routineId", RoutineId::new)?;
        let name = arguments.optional_string("name", None)?;
        let summary = arguments.optional_string("summary", None)?;
        let entries = arguments.plan_entries()?;
        let removes = arguments.removed_movements()?;

        Ok(Self {
            id,
            routine,
            ask: RoutineAsk::revise(name, entries, removes)?,
            summary: summary.map(str::to_owned),
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<ProposedOut, Refusal> {
        let propose = ProposeRoutine::new(
            self.id,
            self.routine,
            self.ask,
            self.summary.as_deref(),
            gym.source().clone(),
        )?;
        let proposed = gym.write(ProposeRoutineAction::new(propose)).await?;

        Ok(ProposedOut::new(&proposed, gym.origin()))
    }
}
