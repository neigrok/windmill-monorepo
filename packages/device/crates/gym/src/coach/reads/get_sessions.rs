use product_gym::reads::receipt::ReadReceipt;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::answer::CoachAnswer;
use crate::coach::input::CallInput;
use crate::coach::reads::get_session::GetSession;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;

// Several workouts whole, in the order they were asked for, and the ids that name none.
pub struct GetSessions<'c> {
    ids: Vec<&'c str>,
    with_review: bool,
}

impl<'c> GetSessions<'c> {
    pub fn new(input: CallInput<'c>) -> Result<GetSessions<'c>, CoachRefusal> {
        Ok(GetSessions {
            ids: input.ids("sessionIds")?,
            with_review: input.flag("review")?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let workouts = gym.log()?.workouts();

        let mut read = ReadReceipt::default();
        let mut found = Vec::new();
        let mut missing = Vec::new();
        for id in &self.ids {
            match workouts.iter().find(|noted| noted.id().as_str() == *id) {
                Some(noted) => {
                    read.saw_whole(noted);
                    found.push(GetSession::told(
                        noted,
                        self.with_review.then_some(&workouts),
                    ));
                }
                None => missing.push(Json::String((*id).into())),
            }
        }

        let told = ObjectBuilder::new()
            .json("sessions", Json::Array(found.into()))
            .json("missingSessionIds", Json::Array(missing.into()));
        Ok(CoachAnswer::new(told.object()).with_read(read))
    }
}
