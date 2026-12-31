use std::collections::BTreeSet;

use product_gym::ids::{MovementId, WorkoutId};
use product_gym::plan::Plan;
use product_gym::values::Revision;
use product_gym::workout::{LoggedWorkout, Workout};
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::model::device_row::DeviceRow;
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica_sqlite::function::LentStore;

use crate::errors::{ReadError, Refused};
use crate::records::{GymScope, PlanLines};
use crate::workout::rack_set::RackSet;

// How a person goes through a workout on this phone: the order of its movements, the one they are at, whether they have hidden it, the set that waits there as they have changed it, and the plan it started with, kept from the first change they make to it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walk {
    order: Vec<MovementId>,
    selected: Option<MovementId>,
    is_hidden: bool,
    dialled: Option<RackSet>,
    started: Option<Plan>,
    // Whether the phone holds a row of it.
    is_kept: bool,
}

impl Walk {
    pub fn key(workout: &WorkoutId) -> String {
        format!("{}:{}", GymScope::WALK, workout.as_str())
    }

    // A row that is no walk says nothing: the workout then goes in the order of its plan.
    pub fn new(row: Option<&Json>) -> Walk {
        let Some(row) = row else {
            return Walk::default();
        };

        let id = |id: &Json| MovementId::new(id.as_str()?).ok();
        let order = row.get("order").and_then(Json::as_array).unwrap_or_default().iter();
        Walk {
            order: order.filter_map(id).collect(),
            selected: row.get("selected").and_then(id),
            is_hidden: row.get("hidden").and_then(Json::as_bool).unwrap_or_default(),
            dialled: row.get("dialled").and_then(RackSet::read),
            started: row.get("startedPlan").and_then(PlanLines::plan),
            is_kept: true,
        }
    }

    pub fn read(store: &mut LentStore<'_, '_>, workout: &WorkoutId) -> Result<Walk, ReadError> {
        let gym = GymScope::new()?;
        let key = BTreeSet::from([Walk::key(workout).into()]);
        let row = DeviceRowsQuery::new(store.registry(), gym.scope(), DeviceRowsPart::Keys(key))?;
        let rows = store.read(&row)?;

        Ok(Walk::new(rows.first().map(DeviceRow::value)))
    }

    // The keys of every walk the phone holds, for a new workout to forget.
    pub fn read_keys(store: &mut LentStore<'_, '_>) -> Result<Vec<Box<str>>, ReadError> {
        let gym = GymScope::new()?;
        let kind = DeviceRowsPart::Kind(GymScope::WALK.into());
        let rows = DeviceRowsQuery::new(store.registry(), gym.scope(), kind)?;
        let rows = store.read(&rows)?;

        let keys = rows.iter().map(DeviceRow::row_key);
        let keys = keys.filter(|key| ![GymScope::FORMER_NAMES, GymScope::DISCARDS].contains(key));
        Ok(keys.map(Box::from).collect())
    }

    pub fn written(&self) -> Json {
        let order = self.order.iter().map(|id| Json::String(id.as_str().into()));
        let selected = self.selected.as_ref();
        let selected = selected.map_or(Json::Null, |id| Json::String(id.as_str().into()));

        let dialled = self.dialled.as_ref().map_or(Json::Null, RackSet::written);

        ObjectBuilder::new()
            .json("order", Json::Array(order.collect()))
            .json("selected", selected)
            .bool("hidden", self.is_hidden)
            .json("dialled", dialled)
            .json(
                "startedPlan",
                self.started.as_ref().map_or(Json::Null, PlanLines::written_plan),
            )
            .object()
    }

    // Beside its workout as it stands: what was planned or logged since joins the end, and what a plan no longer asks for and nobody lifted leaves.
    pub fn beside(self, logged: &LoggedWorkout) -> Walk {
        let planned = logged.workout().planned().iter().map(|line| line.movement());
        let movements: Vec<&MovementId> = planned.chain(logged.movements()).collect();

        let follows_plan = logged.workout().plan().is_some();
        let mut order = self.order;
        order.retain(|id| !follows_plan || movements.contains(&id));
        for id in movements {
            if !order.contains(id) {
                order.push(id.clone());
            }
        }

        let last = logged.sets().last().map(|set| set.movement().clone());
        let selected = self.selected.filter(|id| order.contains(id));
        Walk {
            selected: selected.or(last).or(order.first().cloned()),
            order,
            ..self
        }
    }

    pub fn order(&self) -> &[MovementId] {
        &self.order
    }

    pub fn selected(&self) -> Option<&MovementId> {
        self.selected.as_ref()
    }

    pub fn is_hidden(&self) -> bool {
        self.is_hidden
    }

    // None where the set starts from what the plan and the last time say.
    pub fn dialled(&self) -> Option<&RackSet> {
        self.dialled.as_ref()
    }

    pub fn started(&self) -> Option<&Plan> {
        self.started.as_ref()
    }

    pub fn is_kept(&self) -> bool {
        self.is_kept
    }

    pub fn holds(&self, movement: &MovementId) -> bool {
        self.order.contains(movement)
    }

    // At a movement, or where the person was before where none is named.
    pub fn standing_at(
        self,
        movement: Option<&MovementId>,
        is_hidden: bool,
    ) -> Result<Walk, Refused> {
        if let Some(movement) = movement.filter(|movement| !self.holds(movement)) {
            return Err(Refused::NotInWorkout(movement.clone()));
        }

        Ok(Walk {
            selected: movement.cloned().or(self.selected),
            is_hidden,
            ..self
        })
    }

    pub fn dialling(self, dialled: Option<RackSet>) -> Walk {
        Walk { dialled, ..self }
    }

    // To a place counted from none, and to the end where the walk is shorter.
    pub fn moving(mut self, movement: &MovementId, to: usize) -> Result<Walk, Refused> {
        let Some(from) = self.order.iter().position(|held| held == movement) else {
            return Err(Refused::NotInWorkout(movement.clone()));
        };

        let moved = self.order.remove(from);
        self.order.insert(to.min(self.order.len()), moved);
        Ok(self)
    }

    // The person goes on with what they added.
    pub fn adding(mut self, movement: &MovementId) -> Walk {
        if !self.holds(movement) {
            self.order.push(movement.clone());
        }

        Walk {
            selected: Some(movement.clone()),
            ..self
        }
    }

    pub fn swapping(mut self, movement: &MovementId, with: &MovementId) -> Walk {
        for held in self.order.iter_mut().filter(|held| *held == movement) {
            *held = with.clone();
        }

        Walk {
            selected: self.selected.map(|selected| match selected == *movement {
                true => with.clone(),
                false => selected,
            }),
            ..self
        }
    }

    // Whoever was at it is at the one that takes its place, or at the last one left.
    pub fn removing(mut self, movement: &MovementId) -> Walk {
        let Some(place) = self.order.iter().position(|held| held == movement) else {
            return self;
        };
        self.order.remove(place);

        let next = self.order.get(place).or(self.order.last()).cloned();
        Walk {
            selected: self.selected.filter(|selected| selected != movement).or(next),
            ..self
        }
    }

    // The plan a workout started with, as the phone about to change it finds it, unless the log has stamped a change already.
    pub fn keeping_start(self, workout: &Workout) -> Walk {
        if self.started.is_some() || workout.plan_revision() != Revision::FIRST {
            return self;
        }

        Walk {
            started: workout.plan().cloned(),
            ..self
        }
    }

    // Once the last set a plan asks of the movement is logged, on to the next one that still waits for a set, from the top again past the end. It stays where the set leaves the movement short of its plan or past it.
    pub fn moving_on(self, logged: &LoggedWorkout) -> Walk {
        let Some(last) = logged.sets().last().map(|set| set.movement()) else {
            return self;
        };
        if self.selected.as_ref() != Some(last) || !Walk::is_just_done(last, logged) {
            return self;
        }

        let place = self.order.iter().position(|id| id == last).unwrap_or_default();
        let ahead = self.order.iter().cycle().skip(place + 1).take(self.order.len());
        let next = ahead.into_iter().find(|id| Walk::waits(id, logged)).cloned();
        Walk {
            selected: next.or(self.selected),
            ..self
        }
    }

    fn is_just_done(movement: &MovementId, logged: &LoggedWorkout) -> bool {
        let planned = Walk::planned_sets(movement, logged).unwrap_or_default();

        planned > 0 && logged.movement_sets(movement).len() == planned
    }

    // While its plan asks for more sets than it has or, asking for none, while it has none.
    fn waits(movement: &MovementId, logged: &LoggedWorkout) -> bool {
        let lifted = logged.movement_sets(movement).len();

        match Walk::planned_sets(movement, logged) {
            Some(planned) => lifted < planned.max(1),
            None => logged.workout().plan().is_none() && lifted == 0,
        }
    }

    // None where no line of the plan asks for the movement.
    fn planned_sets(movement: &MovementId, logged: &LoggedWorkout) -> Option<usize> {
        let line = logged.workout().planned().iter().find(|line| line.movement() == movement)?;

        Some(line.targets().sets().unwrap_or_default().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // No service has it, so a version that reads it otherwise lets go of the order a person made. What was not read would be written as nothing.
    #[test]
    fn a_row_of_the_first_version_in_a_shop_is_read_whole() {
        let row = r#"{"dialled":{"exerciseId":"big-lift","number":2,"reps":5,"weightKg":82.5},"hidden":true,"order":["small-lift","big-lift"],"selected":"big-lift","startedPlan":{"entries":[{"exerciseId":"big-lift","restSeconds":90,"sets":[{"reps":5,"weightKg":80}]}],"routine":"Big day"}}"#;
        let row = Json::parse(row.as_bytes()).unwrap();

        assert_eq!(Walk::new(Some(&row)).written(), row);
    }
}
