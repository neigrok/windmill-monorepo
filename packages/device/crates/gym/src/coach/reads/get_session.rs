use product_gym::reads::receipt::ReadReceipt;
use product_gym::reads::review::Review;
use product_gym::workout::{LoggedWorkout, NotedWorkout};
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::log::LogDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;

// A workout whole: what it followed, each set in the order it was done, and how it went where the call asks.
pub struct GetSession<'c> {
    id: &'c str,
    with_review: bool,
}

impl<'c> GetSession<'c> {
    pub fn new(input: CallInput<'c>) -> Result<GetSession<'c>, CoachRefusal> {
        Ok(GetSession {
            id: input.text("sessionId")?,
            with_review: input.flag("review")?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let workouts = gym.log()?.workouts();
        let found = workouts.iter().find(|noted| noted.id().as_str() == self.id);
        let noted = found.ok_or(CoachRefusal::Refused)?;

        let told = GetSession::told(noted, self.with_review.then_some(&workouts));
        let mut read = ReadReceipt::default();
        read.saw_whole(noted);
        Ok(CoachAnswer::new(told).with_read(read))
    }

    // `reviewed_among` are the workouts it is judged beside, none where nobody asked how it went.
    pub fn told(noted: &NotedWorkout, reviewed_among: Option<&Vec<NotedWorkout>>) -> Json {
        let sets = noted.sets().iter().map(LogDocument::set).collect();
        let told = ObjectBuilder::new()
            .json("session", LogDocument::workout(noted.workout()))
            .json("sets", Json::Array(sets));

        let Some(workouts) = reviewed_among else {
            return told.object();
        };
        let others = workouts.iter().filter(|other| other.id() != noted.id());
        let others: Vec<LoggedWorkout> = others.map(NotedWorkout::logged).collect();
        let review = Review::new(&noted.logged(), &others);
        told.json("review", LogDocument::review(&review)).object()
    }
}
