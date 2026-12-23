use domain::coach::{
    Call, CallOutcome, CallRead, Created, CreatedKind, Round, Tally, TurnReceipt, WeekInstant,
};
use domain::errors::ShapeError;
use domain::ids::{SetId, WorkoutId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;

// A part of a Coach message's calls or receipt, with its path from the register: the shapes every client writes.
pub struct CoachShape<'j> {
    value: &'j Json,
    path: String,
}

impl<'j> CoachShape<'j> {
    pub fn new(register: &'static str, value: &'j Json) -> Self {
        Self {
            value,
            path: register.to_owned(),
        }
    }

    pub fn calls(&self) -> Result<Vec<Call>, ShapeError> {
        self.items()?.iter().map(CoachShape::call).collect()
    }

    // A call whose ids outgrew the message kept their counts, which it says of itself.
    pub fn call(&self) -> Result<Call, ShapeError> {
        self.refuse_other_members(&[
            "callId",
            "name",
            "input",
            "outcome",
            "created",
            "read",
            "readTruncated",
            "round",
        ])?;

        let outcome = self.member("outcome")?;
        let outcome_name = outcome.text()?;
        let outcome = CallOutcome::all()
            .into_iter()
            .find(|known| known.name() == outcome_name)
            .ok_or_else(|| outcome.off_shape())?;

        let read = self.member("read")?;
        let read = match self.optional("readTruncated") {
            Some(truncated) => {
                truncated.refuse_unless_true()?;
                CallRead::Counted(read.tally()?)
            }
            None => read.served()?,
        };
        let round = match self.optional("round") {
            Some(round) => Some(Round::new(round.text()?)?),
            None => None,
        };
        let input = self.optional("input").map(|input| Canonical::new(input.value).into_string());

        Ok(Call::new(
            self.member("callId")?.text()?.to_owned(),
            self.member("name")?.text()?.to_owned(),
            input,
            outcome,
            self.member("created")?.created()?,
            read,
            round,
        ))
    }

    pub fn receipt(&self) -> Result<TurnReceipt, ShapeError> {
        self.refuse_other_members(&["read", "results", "truncated"])?;

        let read = self.member("read")?.tally()?;
        let results = self.member("results")?.created()?;
        let is_truncated = match self.optional("truncated") {
            Some(truncated) => {
                truncated.refuse_unless_true()?;
                true
            }
            None => false,
        };
        Ok(TurnReceipt::new(read, results, is_truncated))
    }

    pub fn served(&self) -> Result<CallRead, ShapeError> {
        self.refuse_other_members(&["sessions", "sets", "weeks"])?;

        let mut workouts = Vec::new();
        for workout in self.member("sessions")?.items()? {
            workouts.push(WorkoutId::new(workout.text()?).map_err(ShapeError::Id)?);
        }

        let mut sets = Vec::new();
        for set in self.member("sets")?.items()? {
            sets.push(SetId::new(set.text()?).map_err(ShapeError::Id)?);
        }

        let mut weeks = Vec::new();
        for week in self.member("weeks")?.items()? {
            let start = week.value.as_number().and_then(|number| number.safe_count());
            weeks.push(WeekInstant::new(start.ok_or_else(|| week.off_shape())?)?);
        }

        Ok(CallRead::Served {
            workouts,
            sets,
            weeks,
        })
    }

    pub fn tally(&self) -> Result<Tally, ShapeError> {
        self.refuse_other_members(&["sets", "sessions", "weeks"])?;

        Tally::sent(
            self.member("sets")?.integer()?,
            self.member("sessions")?.integer()?,
            self.member("weeks")?.integer()?,
        )
    }

    pub fn created(&self) -> Result<Vec<Created>, ShapeError> {
        let mut created = Vec::new();
        for record in self.items()? {
            record.refuse_other_members(&["t", "id"])?;

            let kind = record.member("t")?;
            let kind_name = kind.text()?;
            let kind = CreatedKind::all()
                .into_iter()
                .find(|known| known.name() == kind_name)
                .ok_or_else(|| kind.off_shape())?;
            created.push(Created::new(kind, record.member("id")?.text()?)?);
        }
        Ok(created)
    }

    pub fn off_shape(&self) -> ShapeError {
        ShapeError::Member {
            path: self.path.clone(),
        }
    }

    pub fn refuse_other_members(&self, known: &[&str]) -> Result<(), ShapeError> {
        let object = self.value.as_object().ok_or_else(|| self.off_shape())?;
        match object.members().iter().find(|(name, _)| !known.contains(&&**name)) {
            Some((name, _)) => Err(ShapeError::Member {
                path: format!("{}.{name}", self.path),
            }),
            None => Ok(()),
        }
    }

    pub fn refuse_unless_true(&self) -> Result<(), ShapeError> {
        match self.value.as_bool() {
            Some(true) => Ok(()),
            Some(false) | None => Err(self.off_shape()),
        }
    }

    pub fn optional(&self, name: &str) -> Option<CoachShape<'j>> {
        let value = self.value.get(name)?;
        let path = format!("{}.{name}", self.path);
        Some(CoachShape { value, path })
    }

    pub fn member(&self, name: &str) -> Result<CoachShape<'j>, ShapeError> {
        self.optional(name).ok_or_else(|| ShapeError::Member {
            path: format!("{}.{name}", self.path),
        })
    }

    pub fn items(&self) -> Result<Vec<CoachShape<'j>>, ShapeError> {
        let items = self.value.as_array().ok_or_else(|| self.off_shape())?;
        let shapes = items.iter().enumerate().map(|(place, value)| CoachShape {
            value,
            path: format!("{}[{place}]", self.path),
        });
        Ok(shapes.collect())
    }

    pub fn text(&self) -> Result<&'j str, ShapeError> {
        self.value.as_str().ok_or_else(|| self.off_shape())
    }

    pub fn integer(&self) -> Result<i64, ShapeError> {
        let number = self.value.as_number().and_then(|number| number.safe_integer());
        number.ok_or_else(|| self.off_shape())
    }
}
