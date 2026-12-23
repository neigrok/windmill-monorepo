use actions::list_movements::ListMovementsAction;
use actions::reads::Reads;
use actions::update_movement::UpdateMovementAction;
use actions::writes::Writes;
use domain::commands::update_movement::UpdateMovement;
use domain::errors::Refusal as DomainRefusal;
use domain::ids::MovementId;
use domain::movement::{Equipment, LoadCount};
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
        let request = match arguments.value("requestId") {
            Some(_) => Some(arguments.required_string("requestId", Some(Arguments::ID_CHARS))?),
            None => None,
        };

        Ok(Self {
            update: UpdateMovement::new(movement, name, equipment, load_count)?,
            request: request.map(str::to_owned),
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<MovementOut, Refusal> {
        let id = self.update.movement().clone();
        gym.write(UpdateMovementAction::new(self.update, self.request)).await?;

        let movements = gym.read(ListMovementsAction).await?;
        match movements.iter().find(|movement| *movement.id() == id) {
            Some(movement) => Ok(MovementOut::from(movement)),
            None => Err(Refusal::Read(DomainRefusal::UnknownMovement(id))),
        }
    }
}
