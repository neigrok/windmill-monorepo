use product_gym::reads::history::PageLimit;
use product_gym::reads::log::LogPage;
use product_gym::reads::receipt::ReadReceipt;
use product_gym::time::EpochMillis;
use product_gym::workout::{LoggedWorkout, NotedWorkout, Workout};
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::log::LogDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;

// A page of the log, the newest workout first, from the end or from before the last row of the page above it.
pub struct ListSessions<'c> {
    before: EpochMillis,
    // Of the workouts that began at that very instant, those under this id.
    before_id: Option<&'c str>,
    count: usize,
}

impl<'c> ListSessions<'c> {
    const PAGE: u64 = 20;

    pub fn new(input: CallInput<'c>) -> Result<ListSessions<'c>, CoachRefusal> {
        let before = input.optional_count("before", 1..=EpochMillis::MAX.millis())?;
        let before_id = input.optional_text("beforeId")?;
        if before.is_none() && before_id.is_some() {
            return Err(CoachRefusal::InvalidArguments);
        }

        let limits = *PageLimit::RANGE.start() as u64..=*PageLimit::RANGE.end() as u64;
        let count = input.optional_count("limit", limits)?.unwrap_or(ListSessions::PAGE);
        Ok(ListSessions {
            before: before.map_or(EpochMillis::MAX, EpochMillis::new),
            before_id,
            count: count as usize,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let movements = gym.movements()?;
        let log: Vec<LoggedWorkout> =
            gym.log()?.workouts().iter().map(NotedWorkout::logged).collect();

        let mut page: Vec<LoggedWorkout> =
            log.iter().filter(|logged| self.takes(logged.workout())).cloned().collect();
        page.sort_by(|left, right| right.workout().compare_start(left.workout()));
        page.truncate(self.count);

        let mut read = ReadReceipt::default();
        for logged in &page {
            read.saw_workout(logged.workout());
        }

        let rows = LogPage::new(&page, self.count, log, &movements);
        let rows = rows.rows().iter().map(LogDocument::row).collect();
        let told = ObjectBuilder::new().json("sessions", Json::Array(rows));
        Ok(CoachAnswer::new(told.object()).with_read(read))
    }

    fn takes(&self, workout: &Workout) -> bool {
        let is_under = |id: &str| workout.id().as_str() < id;

        workout.started_at() < self.before
            || (workout.started_at() == self.before && self.before_id.is_some_and(is_under))
    }
}
