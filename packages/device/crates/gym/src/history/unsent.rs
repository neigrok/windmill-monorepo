use std::collections::{BTreeMap, BTreeSet};

use product_gym::ids::{SetId, WorkoutId};
use product_gym::intent::Named;
use sync_core::id::RecordId;
use sync_replica::model::references::RecordName;
use sync_replica::queries::arguments::{ScopeNames, ScopePart};
use sync_replica::queries::pending_records::PendingRecordsQuery;
use sync_replica::queries::records::RecordsQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::errors::{ReadError, Unreadable};
use crate::records::{GymScope, GymView, StoredRecord};

// The workouts that are not on the person's account as this phone shows them: those it has not heard of, and those with a set that still waits to be sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnsentWorkouts(BTreeSet<WorkoutId>);

impl UnsentWorkouts {
    // Only what still waits is looked at, however long the log is. A change to a workout that is there, its finish among them, says nothing: what a person looks for on another device is found there.
    fn read(store: &mut LentStore<'_, '_>) -> Result<UnsentWorkouts, ReadError> {
        let gym = GymScope::new()?;
        let drawn = GymView::drawn(store)?;
        let pending = store.read(&PendingRecordsQuery::new(gym.scope().clone()))?;
        let mut unsent = BTreeSet::new();

        for name in pending.iter().filter(|name| name.type_name() == GymScope::SET) {
            let Some(id) = name.id().text() else {
                continue;
            };
            let named = drawn.named(GymScope::SET, &id, StoredRecord::noted_set)?;
            let Named::Alive(noted) = named else {
                continue;
            };
            unsent.insert(noted.set().workout().clone());
        }

        // Only a workout that no set has marked is asked whether the account knows it.
        let of_workouts = pending.iter().filter(|name| name.type_name() == GymScope::WORKOUT);
        let mut unmarked = BTreeMap::new();
        for name in of_workouts {
            let Some(id) = name.id().text() else {
                continue;
            };
            let named = drawn.named(GymScope::WORKOUT, &id, StoredRecord::workout)?;
            let Named::Alive(held) = named else {
                continue;
            };
            let id = held.workout().id().clone();
            if !unsent.contains(&id) {
                unmarked.insert(name.clone(), id);
            }
        }

        let named = ScopeNames::new(gym.scope().clone(), unmarked.keys().cloned().collect());
        let records = store.read(&RecordsQuery::new(ScopePart::Named(named)))?;
        let unknown = unmarked.into_iter().filter(|(name, _)| records.row(name).is_none());
        unsent.extend(unknown.map(|(_, id)| id));

        Ok(UnsentWorkouts(unsent))
    }

    pub fn holds(&self, id: &WorkoutId) -> bool {
        self.0.contains(id)
    }
}

// Of the sets of the workout under way, those the account does not have as they stand here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnsentSets(BTreeSet<SetId>);

impl UnsentSets {
    // The gym is drawn often, so only what waits for the sets asked about is read, however much else waits.
    fn read(
        store: &mut LentStore<'_, '_>,
        asked: BTreeSet<SetId>,
    ) -> Result<UnsentSets, TurnError> {
        let gym = GymScope::new()?;
        let record = |id: &SetId| RecordName::new(GymScope::SET, RecordId::named(id.as_str()));

        let names = asked.iter().map(record).collect();
        let named = ScopeNames::new(gym.scope().clone(), names);
        let records = store.read(&RecordsQuery::new(ScopePart::Named(named)))?;

        let unsent = asked.into_iter().filter(|id| records.is_pending(&record(id)));
        Ok(UnsentSets(unsent.collect()))
    }

    pub fn holds(&self, id: &SetId) -> bool {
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

#[derive(Clone)]
pub(crate) struct ReadUnsentSets(BTreeSet<SetId>);

impl ReadUnsentSets {
    pub fn new(asked: BTreeSet<SetId>) -> ReadUnsentSets {
        ReadUnsentSets(asked)
    }
}

impl ReadingFunction for ReadUnsentSets {
    type Answer = UnsentSets;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        UnsentSets::read(store, self.0)
    }
}
