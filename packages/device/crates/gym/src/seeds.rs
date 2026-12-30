use product_gym::ids::MovementId;
use product_gym::movement::{Equipment, LoadCount, Pattern, SeedMovement, Seeds, Step};
use product_gym::values::Name;
use sync_core::json::Json;

// The movements every account has, as the contract lists them, built into the library.
pub struct SeedList;

impl SeedList {
    const LISTED: &'static str = include_str!("../../../../api-contract/gym/movements.json");

    pub fn seeds() -> Seeds {
        let Some(seeds) = SeedList::read(SeedList::LISTED) else {
            unreachable!("the list built in is read by a test");
        };

        seeds
    }

    fn read(listed: &str) -> Option<Seeds> {
        let listed = Json::parse(listed.as_bytes()).ok()?;
        let seeds = listed.as_array()?.iter().map(SeedList::movement);

        Some(Seeds::new(seeds.collect::<Option<Vec<SeedMovement>>>()?))
    }

    fn movement(row: &Json) -> Option<SeedMovement> {
        let word = |name: &str| row.get(name).and_then(Json::as_str);
        let pattern = word("pattern")?;
        let equipment = word("equipment")?;
        let load_count = match row.get("loadCount") {
            Some(count) => Some(LoadCount::new(count.as_number()?.safe_integer()?).ok()?),
            None => None,
        };

        Some(SeedMovement::new(
            MovementId::new(word("id")?).ok()?,
            Name::new(word("name")?),
            Pattern::all().into_iter().find(|known| known.name() == pattern)?,
            Equipment::all().into_iter().find(|known| known.name() == equipment)?,
            Step::new(row.get("stepKg")?.as_number()?.get()).ok()?,
            load_count,
        ))
    }
}
