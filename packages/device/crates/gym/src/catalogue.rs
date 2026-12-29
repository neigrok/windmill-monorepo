use std::collections::BTreeSet;

use device_kit::draft::Draft;
use product_gym::ids::MovementId;
use product_gym::movement::{Aliases, Movement, MovementOverride, Movements, OwnMovement, Seeds};
use product_gym::reads::volume::{LoadsMoved, SetVolume};
use product_gym::values::{HeldLoad, Name};
use product_gym::workout::LoggedSet;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::model::device_row::DeviceRow;
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::LentStore;

use crate::errors::{ReadError, Refused, Unreadable};
use crate::records::{AliasList, GymScope, GymView, StoredRecord};

// The names movements went by, as this phone keeps them: a search by an old name finds its movement before the account has answered the rename.
#[derive(Clone, Debug, PartialEq)]
pub struct FormerNames(Json);

impl FormerNames {
    // None where no movement was renamed on this phone.
    pub fn new(row: Option<&Json>) -> FormerNames {
        FormerNames(row.cloned().unwrap_or(ObjectBuilder::new().object()))
    }

    pub fn read(store: &mut LentStore<'_, '_>) -> Result<FormerNames, ReadError> {
        let gym = GymScope::new()?;
        let keys = DeviceRowsPart::Keys(BTreeSet::from([GymScope::FORMER_NAMES.into()]));
        let row = DeviceRowsQuery::new(store.registry(), gym.scope(), keys)?;
        let rows = store.read(&row)?;

        Ok(FormerNames::new(rows.first().map(DeviceRow::value)))
    }

    // As a rename leaves them.
    pub fn with_renamed(self, movement: &Movement) -> FormerNames {
        let former = ObjectBuilder::new()
            .str("name", movement.name().as_str())
            .json("aliases", AliasList::written(movement.aliases()));

        let held = self.0.as_object().map(|row| row.members()).unwrap_or_default().iter();
        let held = held.fold(ObjectBuilder::new(), |row, (id, former)| {
            row.json(id, former.clone())
        });
        FormerNames(held.json(movement.id().as_str(), former.object()).object())
    }

    // Beside the rest of an act, where they are not as they were before it.
    pub fn drafted(self, draft: Draft, before: &FormerNames) -> Draft {
        match self == *before {
            true => draft,
            false => draft.with_device_row(GymScope::FORMER_NAMES, Some(self.0)),
        }
    }

    // Kept beside the name a movement was given then: under another one they are another rename's. What is no list of names says nothing, for it only helps a search.
    fn aliases(&self, movement: &Movement) -> Option<Aliases> {
        let former = self.0.get(movement.id().as_str())?;
        let name = former.get("name")?.as_str()?;

        match movement.name() == &Name::new(name) {
            true => AliasList::read(former.get("aliases")?),
            false => None,
        }
    }
}

// Every movement there is to train, by its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Catalogue(Vec<Movement>);

impl Catalogue {
    pub fn new(
        seeds: &Seeds,
        own: Vec<OwnMovement>,
        overrides: Vec<MovementOverride>,
        former_names: &FormerNames,
    ) -> Catalogue {
        let movements = Movements::new(seeds, own, overrides).all().into_iter();
        let movements = movements.map(|movement| match former_names.aliases(&movement) {
            Some(former) => movement.with_former_names(&former),
            None => movement,
        });

        let mut movements: Vec<Movement> = movements.collect();
        order::sort_by(&mut movements, |left, right| {
            (left.name().as_str(), left.id()).cmp(&(right.name().as_str(), right.id()))
        });
        Catalogue(movements)
    }

    pub fn read(
        store: &mut LentStore<'_, '_>,
        seeds: &Seeds,
        kind: ViewKind,
    ) -> Result<Catalogue, ReadError> {
        let gym = GymScope::new()?;
        let own = gym.read_all(
            store,
            kind,
            GymScope::OWN_MOVEMENT,
            StoredRecord::own_movement,
        )?;
        let overrides = gym.read_all(
            store,
            kind,
            GymScope::MOVEMENT_OVERRIDE,
            StoredRecord::movement_override,
        )?;
        let former_names = FormerNames::read(store)?;

        Ok(Catalogue::new(seeds, own, overrides, &former_names))
    }

    // As a reading that holds more than the movements showed them.
    pub fn shown(
        view: &GymView,
        seeds: &Seeds,
        former_names: &FormerNames,
    ) -> Result<Catalogue, Unreadable> {
        let own = view.records(GymScope::OWN_MOVEMENT, StoredRecord::own_movement)?;
        let overrides =
            view.records(GymScope::MOVEMENT_OVERRIDE, StoredRecord::movement_override)?;

        Ok(Catalogue::new(seeds, own, overrides, former_names))
    }

    // With one more, for an act that makes it and uses it at once.
    pub fn with(mut self, movement: Movement) -> Catalogue {
        self.0.push(movement);
        self
    }

    pub fn movements(&self) -> &[Movement] {
        &self.0
    }

    // Whether a set of a movement may have a load.
    pub fn refuse_load(&self, movement: &MovementId, load: HeldLoad) -> Result<(), Refused> {
        let load = load.in_cents();
        if load.is_past_bound() {
            return Err(Refused::SetLoadBound);
        }

        let movement = self.find(movement);
        let takes_assistance = movement.is_none_or(|movement| movement.takes_assistance());
        match load.kg() < 0.0 && !takes_assistance {
            true => Err(Refused::SetLoadFloor),
            false => Ok(()),
        }
    }

    pub fn find(&self, id: &MovementId) -> Option<&Movement> {
        self.0.iter().find(|movement| movement.id() == id)
    }

    // What the sets moved in all, none where one of them cannot be weighed.
    pub fn volume_kg(&self, sets: &[LoggedSet]) -> Option<f64> {
        let parts = sets.iter().map(|set| {
            let moved = self.find(set.movement()).map(LoadsMoved::new);
            SetVolume::new(set.id().clone(), set.load(), set.reps(), moved)
        });

        SetVolume::total_kg(parts.collect())
    }

    // The movements whose name, or a name they went by, holds the words, capitals aside.
    pub fn search(&self, words: &str) -> Vec<&Movement> {
        let words = words.to_lowercase();
        let holds = |name: &Name| name.as_str().to_lowercase().contains(&words);

        let movements = self.0.iter();
        movements
            .filter(|movement| {
                holds(movement.name()) || movement.aliases().names().iter().any(holds)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seeds::SeedList;

    #[test]
    fn a_movement_is_found_by_a_former_name_until_another_rename_takes_its_place() {
        let seeds = SeedList::seeds();
        let id = |id: &str| MovementId::new(id).unwrap();
        let named = |movement: &str, name: &str| {
            MovementOverride::new(
                id(movement),
                Some(Name::new(name)),
                None,
                None,
                Aliases::default(),
            )
        };

        let fresh = Catalogue::new(&seeds, vec![], vec![], &FormerNames::new(None));
        let renamed = |movement: &str, name: &str| {
            let movement = fresh.find(&id(movement)).unwrap().clone();
            movement.edited(Some(&Name::new(name)), None, None)
        };
        let former_names = FormerNames::new(None)
            .with_renamed(&renamed("back-squat", "Big squat"))
            .with_renamed(&renamed("bench-press", "Big press"));

        let overrides = vec![
            named("back-squat", "Big squat"),
            named("bench-press", "Another press"),
        ];
        let catalogue = Catalogue::new(&seeds, vec![], overrides, &former_names);
        let squat = catalogue.find(&id("back-squat")).unwrap();
        let press = catalogue.find(&id("bench-press")).unwrap();
        assert_eq!(catalogue.search("back SQUAT"), [squat]);
        assert_eq!(squat.aliases().names(), [Name::new("Back Squat")]);
        assert_eq!(press.aliases(), &Aliases::default());
    }
}
