use actions::create_routine::CreateRoutineAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::commands::create_routine::CreateRoutine as CreateRoutineCommand;
use product_gym::ids::RoutineId;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::RoutineOut;

// `create_routine`: a new day of the program, answered as it stands.
pub struct CreateRoutine {
    create: CreateRoutineCommand,
}

impl ToolCall for CreateRoutine {
    type Out = RoutineOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_list_routines",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let id = arguments.required_id("id", RoutineId::new)?;
        let name = arguments.required_string("name", None)?;
        let position = arguments.required_integer("position")?;
        let entries = arguments.plan_entries()?;

        Ok(Self {
            create: CreateRoutineCommand::new(id, name, position, entries)?,
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<RoutineOut, Refusal> {
        let routine = gym.write(CreateRoutineAction::new(self.create)).await?;
        Ok(RoutineOut::from(&routine))
    }
}
