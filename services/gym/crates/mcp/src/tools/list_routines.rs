use actions::list_routines::ListRoutinesAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::ids::RoutineId;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::RoutineOut;

// `list_routines`: the program, or one day of it.
pub struct ListRoutines {
    routine: Option<RoutineId>,
}

#[derive(Serialize)]
pub struct RoutinesOut {
    routines: Vec<RoutineOut>,
}

impl ToolCall for ListRoutines {
    type Out = RoutinesOut;

    const EFFECT: Effect = Effect::Read;

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let routine = arguments.optional_id("routineId", RoutineId::new)?;
        Ok(Self { routine })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<RoutinesOut, Refusal> {
        let days = gym.read(ListRoutinesAction::new(self.routine)).await?;

        Ok(RoutinesOut {
            routines: days.iter().map(RoutineOut::from).collect(),
        })
    }
}
