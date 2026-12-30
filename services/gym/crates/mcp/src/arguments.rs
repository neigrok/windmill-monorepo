use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use product_gym::errors::{IdError, ValueError};
use product_gym::ids::{MovementId, SetId, WorkoutId};
use product_gym::plan::{PlanEntry, SetTarget, Targets};
use product_gym::proposal::RoutineIntent;
use product_gym::time::{Day, EpochMillis};
use product_gym::values::{Load, Reps, RestSeconds, TargetReps, Words};
use product_gym::workout::{LoggedSet, NotedSet};
use service_mcp::arguments::{ArgumentRefusal, Arguments};

use crate::refusals::Refusal;

// A call's arguments as gym's values, each by the constructor that judges it, a refusal naming where it was sent.
pub trait GymArguments<'a> {
    // No id is longer, and one past it is not quoted back.
    const ID_CHARS: usize = 128;
    const MOST_IDS: usize = 50;

    fn required_id<T>(&self, name: &str, new: fn(&str) -> Result<T, IdError>)
    -> Result<T, Refusal>;

    fn optional_id<T>(
        &self,
        name: &str,
        new: fn(&str) -> Result<T, IdError>,
    ) -> Result<Option<T>, Refusal>;

    // Ids as they were sent, each once: none where the list is empty.
    fn distinct_ids(&self, name: &str) -> Result<Vec<&'a str>, Refusal>;

    // Ids to look up, as they were sent: one no record could have is one to be told is missing.
    fn sent_ids(&self, name: &str) -> Result<Vec<&'a str>, Refusal>;

    fn required_whole<T>(
        &self,
        name: &str,
        new: fn(i64) -> Result<T, ValueError>,
    ) -> Result<T, Refusal>;

    fn optional_whole<T>(
        &self,
        name: &str,
        new: fn(i64) -> Result<T, ValueError>,
    ) -> Result<Option<T>, Refusal>;

    fn optional_day(&self, name: &str) -> Result<Option<Day>, Refusal>;

    // The id of a call itself, which names no record: any text its receipt can be kept under.
    fn optional_request(&self, name: &str) -> Result<Option<String>, Refusal>;

    fn required_kg<T>(
        &self,
        name: &str,
        new: fn(f64) -> Result<T, ValueError>,
    ) -> Result<T, Refusal>;

    fn optional_kg<T>(
        &self,
        name: &str,
        new: fn(f64) -> Result<T, ValueError>,
    ) -> Result<Option<T>, Refusal>;

    fn required_rows(
        &self,
        name: &str,
        count: RangeInclusive<usize>,
    ) -> Result<Vec<Arguments<'a>>, Refusal>;

    // The lines of a day under `entries`, whole and in order.
    fn plan_entries(&self) -> Result<Vec<PlanEntry>, Refusal>;

    // The movements a day's document takes out, under `removes`.
    fn removed_movements(&self) -> Result<BTreeSet<MovementId>, Refusal>;

    // The sets done under `sets`, in the order sent.
    fn logged_sets(
        &self,
        workout: &WorkoutId,
        count: RangeInclusive<usize>,
    ) -> Result<Vec<NotedSet>, Refusal>;

    // One set done, whose keys these arguments are.
    fn logged_set(&self, workout: &WorkoutId) -> Result<NotedSet, Refusal>;
}

impl<'a> GymArguments<'a> for Arguments<'a> {
    fn required_id<T>(
        &self,
        name: &str,
        new: fn(&str) -> Result<T, IdError>,
    ) -> Result<T, Refusal> {
        let sent = self.required_string(name, Some(Self::ID_CHARS))?;

        new(sent).map_err(|error| Refusal::Id {
            argument: self.path(name),
            error,
        })
    }

    fn optional_id<T>(
        &self,
        name: &str,
        new: fn(&str) -> Result<T, IdError>,
    ) -> Result<Option<T>, Refusal> {
        match self.value(name) {
            Some(_) => self.required_id(name, new).map(Some),
            None => Ok(None),
        }
    }

    fn distinct_ids(&self, name: &str) -> Result<Vec<&'a str>, Refusal> {
        let argument = self.path(name);
        let Some(ids) = self.ids(name, Self::MOST_IDS, Self::ID_CHARS)? else {
            return Err(ArgumentRefusal::MissingArgument { path: argument }.into());
        };

        let mut named = BTreeSet::new();
        for id in &ids {
            if !named.insert(id) {
                return Err(Refusal::Repeated {
                    argument,
                    id: (*id).to_owned(),
                });
            }
        }
        Ok(ids)
    }

    fn sent_ids(&self, name: &str) -> Result<Vec<&'a str>, Refusal> {
        let ids = self.distinct_ids(name)?;
        if ids.is_empty() {
            return Err(Refusal::Empty {
                argument: self.path(name),
            });
        }

        Ok(ids)
    }

    fn required_whole<T>(
        &self,
        name: &str,
        new: fn(i64) -> Result<T, ValueError>,
    ) -> Result<T, Refusal> {
        let sent = self.required_integer(name)?;

        new(sent).map_err(|error| Refusal::Value {
            argument: Some(self.path(name)),
            error,
        })
    }

    fn optional_whole<T>(
        &self,
        name: &str,
        new: fn(i64) -> Result<T, ValueError>,
    ) -> Result<Option<T>, Refusal> {
        match self.value(name) {
            Some(_) => self.required_whole(name, new).map(Some),
            None => Ok(None),
        }
    }

    fn optional_day(&self, name: &str) -> Result<Option<Day>, Refusal> {
        let Some(sent) = self.optional_string(name, None)? else {
            return Ok(None);
        };

        Day::entered(sent).map(Some).map_err(|error| Refusal::Value {
            argument: Some(self.path(name)),
            error,
        })
    }

    fn optional_request(&self, name: &str) -> Result<Option<String>, Refusal> {
        let Some(sent) = self.optional_string(name, None)? else {
            return Ok(None);
        };

        let request = Words::new(sent.to_owned());
        let kept = request.within_chars("a request id", 1..=Self::ID_CHARS);
        kept.map(|request| Some(request.into_text())).map_err(|error| Refusal::Value {
            argument: Some(self.path(name)),
            error,
        })
    }

    fn required_kg<T>(
        &self,
        name: &str,
        new: fn(f64) -> Result<T, ValueError>,
    ) -> Result<T, Refusal> {
        let sent = self.required_number(name)?;

        new(sent).map_err(|error| Refusal::Value {
            argument: Some(self.path(name)),
            error,
        })
    }

    fn optional_kg<T>(
        &self,
        name: &str,
        new: fn(f64) -> Result<T, ValueError>,
    ) -> Result<Option<T>, Refusal> {
        match self.value(name) {
            Some(_) => self.required_kg(name, new).map(Some),
            None => Ok(None),
        }
    }

    fn required_rows(
        &self,
        name: &str,
        count: RangeInclusive<usize>,
    ) -> Result<Vec<Arguments<'a>>, Refusal> {
        let argument = self.path(name);
        let Some(rows) = self.objects(name, *count.end())? else {
            return Err(ArgumentRefusal::MissingArgument { path: argument }.into());
        };
        if rows.len() < *count.start() {
            return Err(Refusal::Empty { argument });
        }

        Ok(rows)
    }

    fn plan_entries(&self) -> Result<Vec<PlanEntry>, Refusal> {
        let mut entries = Vec::new();
        for line in self.required_rows("entries", RoutineIntent::Revise.line_bounds())? {
            let movement = line.required_id("exerciseId", MovementId::new)?;
            let rest = line.optional_whole("restSeconds", RestSeconds::new)?;

            let mut scheme = None;
            if line.value("sets").is_some() {
                let mut targets = Vec::new();
                for set in line.required_rows("sets", Targets::SCHEME)? {
                    let reps = set.optional_whole("reps", TargetReps::new)?;
                    let load = set.optional_kg("weightKg", Load::new)?;
                    targets.push(SetTarget::new(reps, load.map(Load::held)));
                }
                scheme = Some(targets);
            }
            entries.push(PlanEntry::new(movement, Targets::new(scheme, rest)));
        }
        Ok(entries)
    }

    fn removed_movements(&self) -> Result<BTreeSet<MovementId>, Refusal> {
        let ids = self.distinct_ids("removes")?;
        let movements = ids.into_iter().map(MovementId::new).collect::<Result<_, IdError>>();

        movements.map_err(|error| Refusal::Id {
            argument: self.path("removes"),
            error,
        })
    }

    fn logged_sets(
        &self,
        workout: &WorkoutId,
        count: RangeInclusive<usize>,
    ) -> Result<Vec<NotedSet>, Refusal> {
        let rows = self.required_rows("sets", count)?;
        rows.iter().map(|row| row.logged_set(workout)).collect()
    }

    fn logged_set(&self, workout: &WorkoutId) -> Result<NotedSet, Refusal> {
        let id = self.required_id("id", SetId::new)?;
        let movement = self.required_id("exerciseId", MovementId::new)?;
        let load = self.required_kg("weightKg", Load::new)?;
        let reps = self.required_whole("reps", Reps::new)?;
        let completed_at = self.required_whole("completedAt", EpochMillis::entered)?;
        let note = self.optional_string("note", None)?.unwrap_or_default();

        let set = LoggedSet::new(
            id,
            workout.clone(),
            movement,
            load.held(),
            reps,
            completed_at,
        );
        NotedSet::entered(set, note).map_err(|error| Refusal::Value {
            argument: Some(self.path("note")),
            error,
        })
    }
}
