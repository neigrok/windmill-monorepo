use actions::reads::Reads;
use actions::update_movement::UpdateMovementAction;
use actions::writes::Writes;
use product_gym::commands::update_movement::UpdateMovement;
use product_gym::ids::MovementId;
use product_gym::movement::{Equipment, LoadCount};
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::MovementOut;

// `update_exercise`: what a movement is called or loaded with, answered as it stands.
pub struct UpdateExercise {
    update: UpdateMovement,
    request: Option<String>,
}

impl ToolCall for UpdateExercise {
    type Out = MovementOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_list_exercises",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let movement = arguments.required_id("exerciseId", MovementId::new)?;
        let name = arguments.optional_string("name", None)?;
        let loaded = Equipment::all().map(|equipment| (equipment.name(), equipment));
        let equipment = arguments.optional_one_of("equipment", &loaded)?;
        let load_count = arguments.optional_whole("loadCount", LoadCount::new)?;
        let request = arguments.optional_request("requestId")?;

        Ok(Self {
            update: UpdateMovement::new(movement, name, equipment, load_count)?,
            request,
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<MovementOut, Refusal> {
        let movement = gym.write(UpdateMovementAction::new(self.update, self.request)).await?;
        Ok(MovementOut::from(&movement))
    }
}
