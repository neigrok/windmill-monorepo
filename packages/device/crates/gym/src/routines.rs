use std::collections::BTreeSet;

use device_kit::draft::{Draft, RecordWrite};
use product_gym::ids::RoutineId;
use product_gym::routine::Routine;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::LentStore;

use crate::catalogue::Catalogue;
use crate::errors::{ReadError, Refused, Unreadable};
use crate::records::{GymScope, GymView, StoredRecord};

// A person's routines, in the order they put them.
#[derive(Clone, Debug, PartialEq)]
pub struct Routines(Vec<Routine>);

impl Routines {
    pub fn new(mut routines: Vec<Routine>) -> Routines {
        routines.sort_by(|left, right| {
            (left.position(), left.id()).cmp(&(right.position(), right.id()))
        });

        Routines(routines)
    }

    pub fn read(store: &mut LentStore<'_, '_>, kind: ViewKind) -> Result<Routines, ReadError> {
        let gym = GymScope::new()?;
        let routines = gym.read_all(store, kind, GymScope::ROUTINE, StoredRecord::routine)?;

        Ok(Routines::new(routines))
    }

    // As a reading that holds more than the routines showed them.
    pub fn shown(view: &GymView) -> Result<Routines, Unreadable> {
        let routines = view.records(GymScope::ROUTINE, StoredRecord::routine)?;

        Ok(Routines::new(routines))
    }

    pub fn all(&self) -> &[Routine] {
        &self.0
    }

    pub fn find(&self, id: &RoutineId) -> Option<&Routine> {
        self.0.iter().find(|routine| routine.id() == id)
    }

    // Where a new routine goes: after every one that is shown.
    pub fn next_position(&self) -> u32 {
        let last = self.0.last().map(Routine::position);

        last.map_or(0, |last| {
            last.saturating_add(1).min(*Routine::POSITIONS.end())
        })
    }

    // Each routine moved to its place in the order, which names every one that is shown, once.
    pub fn reorder(&self, order: &[RoutineId]) -> Result<Option<Draft>, Refused> {
        let shown: BTreeSet<&RoutineId> = self.0.iter().map(Routine::id).collect();
        let named: BTreeSet<&RoutineId> = order.iter().collect();
        if named != shown || order.len() != shown.len() {
            return Err(Refused::OtherRoutines);
        }

        let mut draft = Draft::new();
        let mut is_moved = false;
        for (position, id) in (0_u32..).zip(order) {
            if self.find(id).is_some_and(|routine| routine.position() == position) {
                continue;
            }

            let place = Json::Number(Number::count(u64::from(position)));
            let id = RecordId::named(id.as_str());
            draft = draft
                .with(RecordWrite::update(GymScope::ROUTINE, id).with_value("position", place));
            is_moved = true;
        }

        Ok(is_moved.then_some(draft))
    }

    // One that is not shown is deleted already.
    pub fn deletion(&self, id: &RoutineId) -> Option<Draft> {
        self.find(id)?;

        let deletion = RecordWrite::delete(GymScope::ROUTINE, RecordId::named(id.as_str()));
        Some(Draft::new().with(deletion))
    }
}

// The routines beside the movements their lines name, both of one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    routines: Routines,
    catalogue: Catalogue,
}

impl Program {
    pub fn shown(view: &GymView, catalogue: Catalogue) -> Result<Program, Unreadable> {
        Ok(Program {
            routines: Routines::shown(view)?,
            catalogue,
        })
    }

    pub fn routines(&self) -> &Routines {
        &self.routines
    }

    pub fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }
}

#[cfg(test)]
mod tests {
    use product_gym::values::Name;

    use super::*;

    #[test]
    fn an_order_names_every_routine_once() {
        let id = |id: &str| RoutineId::new(id).unwrap();
        let routine = |routine: &str, position: u32| {
            Routine::new(id(routine), Name::new("Big day"), vec![]).with_position(position)
        };
        let routines = Routines::new(vec![routine("routine1", 0), routine("routine2", 1)]);

        let twice = [id("routine2"), id("routine1"), id("routine1")];
        assert_eq!(routines.reorder(&twice).err(), Some(Refused::OtherRoutines));
        assert!(routines.reorder(&twice[..2]).unwrap().is_some());
        assert!(routines.reorder(&[id("routine1"), id("routine2")]).unwrap().is_none());
    }
}
