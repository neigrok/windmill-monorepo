use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use product_gym::commands::propose_routine::ProposeRoutine;
use product_gym::ids::MovementId;
use product_gym::plan::{PlanEntry, SetTarget, Targets};
use product_gym::routine::Routine;
use product_gym::values::{HeldLoad, Name};
use sync_core::json::Json;
use sync_core::number::Number;

use crate::coach::refusal::CoachRefusal;
use crate::records::PlanLines;
use crate::routine_save::RoutineSave;

// What a call sends, read by name and held to the bounds that a strict schema cannot state. A member that is null was not sent.
#[derive(Clone, Copy)]
pub struct CallInput<'c>(&'c Json);

impl<'c> CallInput<'c> {
    const IDS: usize = 50;
    const ID_CHARS: usize = 128;

    pub fn new(input: &'c Json) -> CallInput<'c> {
        CallInput(input)
    }

    pub fn text(self, member: &str) -> Result<&'c str, CoachRefusal> {
        self.optional_text(member)?.ok_or(CoachRefusal::InvalidArguments)
    }

    pub fn optional_text(self, member: &str) -> Result<Option<&'c str>, CoachRefusal> {
        match self.member(member) {
            Some(value) => value.as_str().map(Some).ok_or(CoachRefusal::InvalidArguments),
            None => Ok(None),
        }
    }

    // A name by the letters it may have. What a record holds of it is measured in bytes, by a rule of its own.
    pub fn name(self) -> Result<Option<&'c str>, CoachRefusal> {
        self.optional_text_within("name", *Name::BYTES.end())
    }

    pub fn summary(self) -> Result<Option<&'c str>, CoachRefusal> {
        self.optional_text_within("summary", *ProposeRoutine::SUMMARY_BYTES.end())
    }

    pub fn flag(self, member: &str) -> Result<bool, CoachRefusal> {
        match self.member(member) {
            Some(value) => value.as_bool().ok_or(CoachRefusal::InvalidArguments),
            None => Ok(false),
        }
    }

    pub fn optional_count(
        self,
        member: &str,
        range: RangeInclusive<u64>,
    ) -> Result<Option<u64>, CoachRefusal> {
        let Some(value) = self.member(member) else {
            return Ok(None);
        };

        let count = value.as_number().and_then(Number::safe_count);
        let count = count.filter(|count| range.contains(count));
        count.map(Some).ok_or(CoachRefusal::InvalidArguments)
    }

    pub fn optional_number(self, member: &str) -> Result<Option<f64>, CoachRefusal> {
        match self.member(member) {
            Some(value) => {
                value.as_number().map(Number::get).map(Some).ok_or(CoachRefusal::InvalidArguments)
            }
            None => Ok(None),
        }
    }

    // Each once: a list that names one twice is no list of ids.
    pub fn ids(self, member: &str) -> Result<Vec<&'c str>, CoachRefusal> {
        let ids = self.member(member).and_then(Json::as_array).unwrap_or_default().iter();
        let ids: Option<Vec<&str>> = ids.map(Json::as_str).collect();
        let ids = ids.ok_or(CoachRefusal::InvalidArguments)?;

        let is_long = |id: &&str| id.chars().count() > CallInput::ID_CHARS;
        let named: BTreeSet<&str> = ids.iter().copied().collect();
        if ids.len() > CallInput::IDS || named.len() != ids.len() || ids.iter().any(is_long) {
            return Err(CoachRefusal::InvalidArguments);
        }

        Ok(ids)
    }

    // The movements a proposal takes out, which it has to say even where it takes out none.
    pub fn removes(self) -> Result<BTreeSet<MovementId>, CoachRefusal> {
        if self.member("removes").is_none() {
            return Err(CoachRefusal::InvalidArguments);
        }

        let removes = self.ids("removes")?.into_iter().map(MovementId::new);
        removes.collect::<Result<BTreeSet<MovementId>, _>>().map_err(|_| CoachRefusal::Refused)
    }

    // The lines of a routine or a plan, their loads to the cent, as a record keeps them. Every bound is read before any movement's id.
    pub fn lines(self) -> Result<Vec<PlanEntry>, CoachRefusal> {
        let lines = self.member("entries").and_then(Json::as_array);
        let lines = lines.ok_or(CoachRefusal::InvalidArguments)?;
        let targets: Option<Vec<Targets>> = lines.iter().map(PlanLines::targets).collect();
        let targets = targets.ok_or(CoachRefusal::InvalidArguments)?;

        let is_long = |targets: &Targets| {
            targets.sets().is_some_and(|sets| sets.len() > *Targets::SCHEME.end())
        };
        if lines.len() > *RoutineSave::LINES.end() || targets.iter().any(is_long) {
            return Err(CoachRefusal::InvalidArguments);
        }

        let in_cents =
            |set: &SetTarget| SetTarget::new(set.reps(), set.load().map(HeldLoad::in_cents));
        let entries = lines.iter().zip(targets).map(|(line, targets)| {
            let movement = CallInput(line).text("exerciseId")?;
            let movement = MovementId::new(movement).map_err(|_| CoachRefusal::Refused)?;
            let sets = targets.sets().map(|sets| sets.iter().map(in_cents).collect());

            Ok(PlanEntry::new(movement, Targets::new(sets, targets.rest())))
        });
        entries.collect()
    }

    pub fn position(self) -> Result<u32, CoachRefusal> {
        let range = u64::from(*Routine::POSITIONS.start())..=u64::from(*Routine::POSITIONS.end());
        let position = self.optional_count("position", range)?;

        position
            .and_then(|position| u32::try_from(position).ok())
            .ok_or(CoachRefusal::InvalidArguments)
    }

    fn optional_text_within(
        self,
        member: &str,
        chars: usize,
    ) -> Result<Option<&'c str>, CoachRefusal> {
        let text = self.optional_text(member)?;

        match text.is_some_and(|text| text.chars().count() > chars) {
            true => Err(CoachRefusal::InvalidArguments),
            false => Ok(text),
        }
    }

    fn member(self, member: &str) -> Option<&'c Json> {
        self.0.get(member).filter(|value| **value != Json::Null)
    }
}
