use product_gym::reads::program::ProgramDay;
use product_gym::workout::Workout;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::program::ProgramDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;

// The program, the routine trained last first, each with the change that waits on it. Of one routine where the call names it.
pub struct ListRoutines<'c> {
    only: Option<&'c str>,
}

impl<'c> ListRoutines<'c> {
    pub fn new(input: CallInput<'c>) -> Result<ListRoutines<'c>, CoachRefusal> {
        Ok(ListRoutines {
            only: input.optional_text("routineId")?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let mut routines = gym.routines()?;
        routines.retain(|routine| !routine.entries().is_empty());
        if let Some(only) = self.only {
            routines.retain(|routine| routine.id().as_str() == only);
            if routines.is_empty() {
                return Err(CoachRefusal::Refused.into());
            }
        }

        let workouts = gym.log()?.workouts();
        let workouts: Vec<Workout> = workouts.iter().map(|noted| noted.workout().clone()).collect();
        let days = ProgramDay::all(routines, &workouts, &gym.routine_proposals()?);

        let days = days.iter().map(ProgramDocument::day).collect();
        let told = ObjectBuilder::new().json("routines", Json::Array(days));
        Ok(CoachAnswer::new(told.object()))
    }
}
