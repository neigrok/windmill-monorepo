use std::collections::BTreeSet;

use product_gym::ids::WorkoutId;
use sync_core::id::RecordId;
use sync_replica::model::references::RecordName;
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::records::RecordsQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::errors::{ReadError, Unreadable};
use crate::records::{GymScope, GymView, StoredRecord};

// The workouts that are not on the person's account as this phone shows them: those it has not heard of, and those with a set that still waits to be sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnsentWorkouts(BTreeSet<WorkoutId>);

impl UnsentWorkouts {
    pub fn new(unsent: BTreeSet<WorkoutId>) -> UnsentWorkouts {
        UnsentWorkouts(unsent)
    }

    // A change to a workout that is there, its finish among them, says nothing: what a person looks for on another device is found there.
    fn read(store: &mut LentStore<'_, '_>) -> Result<UnsentWorkouts, ReadError> {
        let gym = GymScope::new()?;
        let drawn = GymView::drawn(store)?;
        let mut unsent = BTreeSet::new();

        let of_type = ScopeType::new(store.registry(), gym.scope().clone(), GymScope::WORKOUT)?;
        let records = store.read(&RecordsQuery::new(ScopePart::OneType(of_type)))?;
        for held in drawn.records(GymScope::WORKOUT, StoredRecord::workout)? {
            let id = held.workout().id();
            let name = RecordName::new(GymScope::WORKOUT, RecordId::named(id.as_str()));
            if records.row(&name).is_none() {
                unsent.insert(id.clone());
            }
        }

        let of_type = ScopeType::new(store.registry(), gym.scope().clone(), GymScope::SET)?;
        let records = store.read(&RecordsQuery::new(ScopePart::OneType(of_type)))?;
        for noted in drawn.records(GymScope::SET, StoredRecord::noted_set)? {
            let set = noted.set();
            let name = RecordName::new(GymScope::SET, RecordId::named(set.id().as_str()));
            if records.is_pending(&name) {
                unsent.insert(set.workout().clone());
            }
        }

        Ok(UnsentWorkouts(unsent))
    }

    pub fn holds(&self, id: &WorkoutId) -> bool {
        self.0.contains(id)
    }
}

#[derive(Clone)]
pub(crate) struct ReadUnsent;

impl ReadingFunction for ReadUnsent {
    type Answer = Result<UnsentWorkouts, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        ReadError::answered(UnsentWorkouts::read(store))
    }
}
