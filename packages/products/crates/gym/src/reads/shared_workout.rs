use std::collections::BTreeMap;

use crate::ids::MovementId;
use crate::movement::Movements;
use crate::values::Name;
use crate::workout::{NotedSet, NotedWorkout, Workout};

// What a link to a workout opens: the workout, and what its movements are called. One that no longer resolves has no name.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedWorkout {
    whole: NotedWorkout,
    names: BTreeMap<MovementId, Name>,
}

impl SharedWorkout {
    pub fn new(whole: NotedWorkout, movements: &Movements) -> SharedWorkout {
        let names = whole
            .sets()
            .iter()
            .filter_map(|noted| movements.find(noted.set().movement()))
            .map(|movement| (movement.id().clone(), movement.name().clone()))
            .collect();

        SharedWorkout { whole, names }
    }

    pub fn workout(&self) -> &Workout {
        self.whole.workout()
    }

    pub fn sets(&self) -> &[NotedSet] {
        self.whole.sets()
    }

    pub fn movement_name(&self, movement: &MovementId) -> Option<&str> {
        self.names.get(movement).map(Name::as_str)
    }
}
