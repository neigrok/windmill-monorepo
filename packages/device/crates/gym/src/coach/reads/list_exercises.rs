use product_gym::collation::CollationKey;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::program::ProgramDocument;
use crate::coach::refusal::Unanswered;
use crate::coach::standing_gym::StandingGym;

// Every movement there is, by its pattern and then by its name.
pub struct ListExercises;

impl ListExercises {
    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let mut movements = gym.movements()?.all();
        movements.sort_by_cached_key(|movement| {
            (
                movement.pattern().name(),
                CollationKey::new(movement.name().as_str()),
                movement.id().clone(),
            )
        });

        let movements = movements.iter().map(ProgramDocument::movement).collect();
        let told = ObjectBuilder::new().json("exercises", Json::Array(movements));
        Ok(CoachAnswer::new(told.object()))
    }
}
