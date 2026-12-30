use actions::create_movement::CreateMovementAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::commands::create_movement::CreateMovement;
use product_gym::ids::MovementId;
use product_gym::movement::{Equipment, Pattern, Step};
use service_mcp::arguments::{ArgumentRefusal, Arguments};
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::MovementOut;

// `create_exercise`: a movement of the person's own, answered as it stands.
pub struct CreateExercise {
    create: CreateMovement,
}

impl ToolCall for CreateExercise {
    type Out = MovementOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_list_exercises",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let id = arguments.required_id("id", MovementId::new)?;
        let name = arguments.required_string("name", None)?;
        let patterns = Pattern::all().map(|pattern| (pattern.name(), pattern));
        let Some(pattern) = arguments.optional_one_of("pattern", &patterns)? else {
            let path = arguments.path("pattern");
            return Err(ArgumentRefusal::MissingArgument { path }.into());
        };
        let loaded = Equipment::all().map(|equipment| (equipment.name(), equipment));
        let Some(equipment) = arguments.optional_one_of("equipment", &loaded)? else {
            let path = arguments.path("equipment");
            return Err(ArgumentRefusal::MissingArgument { path }.into());
        };
        let step = arguments.optional_kg("stepKg", Step::new)?;

        Ok(Self {
            create: CreateMovement::new(id, name, pattern, equipment, step)?,
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<MovementOut, Refusal> {
        let movement = gym.write(CreateMovementAction::new(self.create)).await?;
        Ok(MovementOut::from(&movement))
    }
}
