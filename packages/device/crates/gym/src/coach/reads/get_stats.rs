use product_gym::reads::receipt::ReadReceipt;
use product_gym::reads::stats::Statistics;
use product_gym::workout::{LoggedWorkout, NotedWorkout};
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::log::LogDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;

// Every week from the first trained to the last, and how each movement went, or one of them where the call names it.
pub struct GetStats<'c> {
    only: Option<&'c str>,
}

impl<'c> GetStats<'c> {
    pub fn new(input: CallInput<'c>) -> Result<GetStats<'c>, CoachRefusal> {
        Ok(GetStats {
            only: input.optional_text("exerciseId")?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let log: Vec<LoggedWorkout> =
            gym.log()?.workouts().iter().map(NotedWorkout::logged).collect();
        let stats = Statistics::new(&log);

        let mut read = ReadReceipt::default();
        for week in stats.weeks() {
            read.saw_week(week.week());
        }

        let weeks = stats.weeks().iter().map(LogDocument::week).collect();
        let movements = stats.movements().iter();
        let movements =
            movements.filter(|line| self.only.is_none_or(|only| line.movement().as_str() == only));
        let movements = movements.map(LogDocument::movement).collect();
        let told = ObjectBuilder::new()
            .json("weeks", Json::Array(weeks))
            .json("movements", Json::Array(movements));
        Ok(CoachAnswer::new(told.object()).with_read(read))
    }
}
