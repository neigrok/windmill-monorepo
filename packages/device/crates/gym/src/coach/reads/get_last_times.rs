use product_gym::reads::receipt::ReadReceipt;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::answer::CoachAnswer;
use crate::coach::input::CallInput;
use crate::coach::reads::last_time::MovementMemory;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;

// The last time of several movements, in the order they were asked for, and the ids that name none.
pub struct GetLastTimes<'c> {
    movements: Vec<&'c str>,
}

impl<'c> GetLastTimes<'c> {
    pub fn new(input: CallInput<'c>) -> Result<GetLastTimes<'c>, CoachRefusal> {
        Ok(GetLastTimes {
            movements: input.ids("exerciseIds")?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let movements = gym.movements()?;
        let workouts = gym.log()?.workouts();

        let mut read = ReadReceipt::default();
        let mut found = Vec::new();
        let mut missing = Vec::new();
        for id in &self.movements {
            match MovementMemory::new(id, &movements, &workouts) {
                Some(memory) => {
                    memory.receive(&mut read);
                    found.push(memory.told().bool("trained", memory.is_trained()).object());
                }
                None => missing.push(Json::String((*id).into())),
            }
        }

        let told = ObjectBuilder::new()
            .json("exercises", Json::Array(found.into()))
            .json("missingExerciseIds", Json::Array(missing.into()));
        Ok(CoachAnswer::new(told.object()).with_read(read))
    }
}
