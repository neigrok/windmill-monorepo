use actions::list_movements::ListMovementsAction;
use actions::reads::Reads;
use actions::writes::Writes;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::refusals::Refusal;
use crate::shapes::MovementOut;

// `list_exercises`: every movement a set may name, the seeded ones and the person's own.
pub struct ListExercises;

#[derive(Serialize)]
pub struct ExercisesOut {
    exercises: Vec<MovementOut>,
}

impl ToolCall for ListExercises {
    type Out = ExercisesOut;

    const EFFECT: Effect = Effect::Read;

    fn new(_arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        Ok(Self)
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<ExercisesOut, Refusal> {
        let movements = gym.read(ListMovementsAction).await?;

        Ok(ExercisesOut {
            exercises: movements.iter().map(MovementOut::from).collect(),
        })
    }
}
