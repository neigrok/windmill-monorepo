use product_gym::time::Day;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::answer::CoachAnswer;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;
use crate::records::Kilograms;

// What the person weighed between two days, both of them included, the oldest first.
pub struct ListBodyweight {
    from: Option<Day>,
    to: Option<Day>,
}

impl ListBodyweight {
    pub fn new(input: CallInput<'_>) -> Result<ListBodyweight, CoachRefusal> {
        let day = |member: &str| match input.optional_text(member)? {
            Some(day) => Day::entered(day).map(Some).map_err(|_| CoachRefusal::Refused),
            None => Ok(None),
        };

        Ok(ListBodyweight {
            from: day("from")?,
            to: day("to")?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let mut weigh_ins = gym.weigh_ins()?;
        weigh_ins.retain(|weigh_in| {
            self.from.is_none_or(|from| from <= weigh_in.day())
                && self.to.is_none_or(|to| weigh_in.day() <= to)
        });
        weigh_ins.sort_by_key(|weigh_in| weigh_in.day());

        let entries = weigh_ins.iter().map(|weigh_in| {
            ObjectBuilder::new()
                .str("dateLocal", &weigh_in.day().text())
                .json("weightKg", Kilograms::written(weigh_in.weight().kg()))
                .object()
        });
        let told = ObjectBuilder::new().json("entries", Json::Array(entries.collect()));
        Ok(CoachAnswer::new(told.object()))
    }
}
