use product_gym::errors::IdError;
use product_gym::ids::MovementId;
use product_gym::movement::{SeedMovement, Seeds};
use sync_core::json::Json;

use crate::errors::SeedError;
use crate::wire::WireValue;

// The movements every account begins with, as the contract lists them for the apps and the service alike.
pub struct SeedList(Json);

impl SeedList {
    pub const MOVEMENTS: &'static [u8] =
        include_bytes!("../../../../../packages/api-contract/gym/movements.json");

    pub fn new() -> Result<Self, SeedError> {
        Json::parse(Self::MOVEMENTS).map(Self).map_err(SeedError::NotJson)
    }

    // A movement's place in the list counts from one, as an error names it.
    pub fn seeds(&self) -> Result<Seeds, SeedError> {
        let listed = self.0.as_array().ok_or(SeedError::NotAList)?;

        let mut seeds = Vec::with_capacity(listed.len());
        for (line, movement) in (1..).zip(listed) {
            let movement = WireValue::new(movement);
            seeds.push(Self::seed(line, movement)?);
        }
        Ok(Seeds::new(seeds))
    }

    pub fn seed(line: usize, movement: WireValue<'_>) -> Result<SeedMovement, SeedError> {
        let missing = |member: &'static str| SeedError::Member { line, member };

        let id = movement.member("id").and_then(WireValue::text).ok_or(missing("id"))?;
        let id = MovementId::new(id).map_err(|error: IdError| SeedError::Id { line, error })?;
        let name = movement.member("name").and_then(WireValue::name).ok_or(missing("name"))?;
        let pattern = movement.member("pattern").and_then(WireValue::pattern);
        let equipment = movement.member("equipment").and_then(WireValue::equipment);
        let step = movement.member("stepKg").and_then(WireValue::step);
        let load_count = match movement.member("loadCount") {
            Some(count) => Some(count.load_count().ok_or(missing("loadCount"))?),
            None => None,
        };

        Ok(SeedMovement::new(
            id,
            name,
            pattern.ok_or(missing("pattern"))?,
            equipment.ok_or(missing("equipment"))?,
            step.ok_or(missing("stepKg"))?,
            load_count,
        ))
    }
}
