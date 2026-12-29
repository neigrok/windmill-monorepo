use product_gym::ids::MovementId;
use product_gym::values::{HeldLoad, Reps};
use product_gym::workout::LoggedWorkout;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

use crate::errors::Refused;
use crate::records::Kilograms;

// The set that waits on the rack, with the numbers it would be logged with. Its own number is counted from one among the sets of its movement.
#[derive(Clone, Debug, PartialEq)]
pub struct RackSet {
    movement: MovementId,
    number: usize,
    load: HeldLoad,
    reps: Reps,
}

impl RackSet {
    pub fn new(movement: MovementId, number: usize, load: HeldLoad, reps: Reps) -> RackSet {
        RackSet {
            movement,
            number,
            load,
            reps,
        }
    }

    // As a person typed it.
    pub fn typed(
        movement: MovementId,
        number: usize,
        load: HeldLoad,
        reps: i64,
    ) -> Result<RackSet, Refused> {
        let reps = Reps::new(reps).map_err(|_| Refused::SetReps)?;

        Ok(RackSet::new(movement, number, load, reps))
    }

    // None for a row that is no such set.
    pub fn read(row: &Json) -> Option<RackSet> {
        let movement = MovementId::new(row.get("exerciseId")?.as_str()?).ok()?;
        let number = row.get("number")?.as_number()?.safe_count()?;
        let load = HeldLoad::new(row.get("weightKg")?.as_number()?.get()).ok()?;
        let reps = row.get("reps")?.as_number()?.safe_integer()?;

        RackSet::typed(movement, usize::try_from(number).ok()?, load, reps).ok()
    }

    pub fn written(&self) -> Json {
        let count = |count: u64| Json::Number(Number::count(count));

        ObjectBuilder::new()
            .str("exerciseId", self.movement.as_str())
            .json("number", count(self.number as u64))
            .json("weightKg", Kilograms::written(self.load.kg()))
            .json("reps", count(u64::from(self.reps.count())))
            .object()
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn number(&self) -> usize {
        self.number
    }

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }

    // Whether it is the next one of its movement, and not one that was logged or taken back since.
    pub fn waits(&self, logged: &LoggedWorkout) -> bool {
        self.number == logged.movement_sets(&self.movement).len() + 1
    }
}
