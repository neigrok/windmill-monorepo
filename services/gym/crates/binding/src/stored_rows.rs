use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use domain::ids::{MovementId, WorkoutId};
use domain::intent::Named;
use domain::movement::{Movements, Seeds};
use domain::rows::Rows;
use domain::workout::{LoggedSet, LoggedWorkout, Workout};
use sync_core::id::{RecordId, RecordKey, ScopeKey};
use sync_core::row::Row;
use sync_core::stamp::Stamp;
use sync_server::errors::RuleError;
use sync_server::ports::product::{Change, IdState, Locked, OwnScope};

use crate::declarations::{Declarations, GymLink, GymType, LinkRead};
use crate::errors::CodecError;
use crate::records::{GymRecord, StoredRecord};

// What one admission has read of the account, as the engine stores it: the alive rows, and the ids it cannot give.
pub struct StoredRows {
    declarations: Arc<Declarations>,
    scope: ScopeKey,
    alive: BTreeMap<RecordKey, Row>,
    dead: BTreeSet<RecordKey>,
    foreign: BTreeSet<RecordKey>,
    // The records the intent itself wrote, which stay as they stood before it whatever a later read finds.
    written: BTreeSet<RecordKey>,
    // The birth stamp of each record met, which a server write of it carries.
    borns: BTreeMap<RecordKey, Stamp>,
}

impl StoredRows {
    pub fn new(declarations: Arc<Declarations>, scope: &ScopeKey) -> Self {
        Self {
            declarations,
            scope: scope.clone(),
            alive: BTreeMap::new(),
            dead: BTreeSet::new(),
            foreign: BTreeSet::new(),
            written: BTreeSet::new(),
            borns: BTreeMap::new(),
        }
    }

    // The records an intent wrote, each as it was stored before; one it created brings its birth alone.
    pub fn with_written(mut self, joined: &[Change]) -> Self {
        for change in joined {
            if let Some(before) = change.before() {
                self.keep(before);
            }

            let after = change.after();
            let key = RecordKey::new(after.type_decl().id(), after.id().clone());
            if let Some(born) = after.record().lattices().born() {
                self.borns.insert(key.clone(), born.stamp());
            }
            self.written.insert(key);
        }
        self
    }

    pub fn keep(&mut self, row: &Row) {
        let key = RecordKey::new(row.type_decl().id(), row.id().clone());
        if self.written.contains(&key) {
            return;
        }

        if let Some(born) = row.record().lattices().born() {
            self.borns.insert(key.clone(), born.stamp());
        }
        if row.record().is_alive() {
            self.alive.insert(key, row.clone());
        } else {
            self.dead.insert(key);
        }
    }

    // An id read once, or written by the intent, is not read again.
    pub fn is_met(&self, key: &RecordKey) -> bool {
        self.written.contains(key)
            || self.alive.contains_key(key)
            || self.dead.contains(key)
            || self.foreign.contains(key)
    }

    // Records by id, dead and spent ones known as dead.
    pub async fn find<T, O: OwnScope<T>>(
        &mut self,
        gym_type: GymType,
        ids: &BTreeSet<&str>,
        own: &mut O,
    ) -> Result<(), RuleError> {
        let keys = ids.iter().map(|id| self.declarations.key(gym_type, id));
        let unmet = keys.filter(|key| !self.is_met(key)).map(|key| key.id().clone());
        let unmet: Vec<RecordId> = unmet.collect();
        if unmet.is_empty() {
            return Ok(());
        }

        let type_decl = Arc::clone(self.declarations.type_decl(gym_type));
        let scope = own.own_scope();
        let found = own.find_stored(&scope, &type_decl, &unmet).await?;

        for stored in found {
            match stored.alive_row() {
                Some(row) => self.keep(row),
                None => {
                    self.dead.insert(RecordKey::new(type_decl.id(), stored.id().clone()));
                }
            }
        }
        Ok(())
    }

    // The record under an id a command would create, told from another account's.
    pub async fn find_claimed<T, L: Locked<T>>(
        &mut self,
        gym_type: GymType,
        id: &str,
        locked: &mut L,
    ) -> Result<(), RuleError> {
        self.find(gym_type, &BTreeSet::from([id]), locked).await?;

        let key = self.declarations.key(gym_type, id);
        if self.is_met(&key) {
            return Ok(());
        }

        let type_decl = Arc::clone(self.declarations.type_decl(gym_type));
        let scope = locked.own_scope();
        let states = locked.find_id_states(&scope, &type_decl, &[key.id().clone()]).await?;
        if states.get(key.id()) == Some(&IdState::Foreign) {
            self.foreign.insert(key);
        }
        Ok(())
    }

    // The alive records a link names one of these ids by, each read through the index its link has.
    pub async fn find_linked<T, O: OwnScope<T>>(
        &mut self,
        link: GymLink,
        ids: &BTreeSet<&str>,
        own: &mut O,
    ) -> Result<(), RuleError> {
        if ids.is_empty() {
            return Ok(());
        }

        let declarations = Arc::clone(&self.declarations);
        match link.read() {
            LinkRead::Children => {
                let keys = ids.iter().map(|id| declarations.key(link.target(), id));
                let parents: Vec<_> = keys.map(|key| (own.own_scope(), key)).collect();
                let children =
                    own.find_children(&parents, declarations.type_decl(link.gym_type())).await?;
                for row in children.values() {
                    self.keep(row);
                }
            }
            LinkRead::ByRef => {
                let field = declarations.field(link.gym_type(), link.field());
                let ids: Vec<RecordId> = ids.iter().map(|id| RecordId::named(id)).collect();
                let scope = own.own_scope();
                for row in own.find_by_ref(&scope, field, &ids).await? {
                    self.keep(&row);
                }
            }
        }
        Ok(())
    }

    // The rows that say what movements are: an own one's, where no seed is, and for a line what its person said of it.
    pub async fn find_movements<T, O: OwnScope<T>>(
        &mut self,
        logged: &BTreeSet<&MovementId>,
        planned: &BTreeSet<&MovementId>,
        seeds: &Seeds,
        own: &mut O,
    ) -> Result<(), RuleError> {
        let unseeded = logged.union(planned).filter(|id| seeds.find(id).is_none());
        let unseeded = unseeded.map(|id| id.as_str()).collect();
        self.find(GymType::Movement, &unseeded, own).await?;

        let planned = planned.iter().map(|id| id.as_str()).collect();
        self.find(GymType::MovementOverride, &planned, own).await
    }

    pub fn born(&self, gym_type: GymType, id: &str) -> Option<Stamp> {
        self.borns.get(&self.declarations.key(gym_type, id)).copied()
    }

    pub fn row(&self, gym_type: GymType, id: &str) -> Option<&Row> {
        self.alive.get(&self.declarations.key(gym_type, id))
    }

    // What stands under an id; one never read, or found nowhere, is unknown.
    pub fn named<R: GymRecord>(&self, id: &str) -> Result<Named<R>, CodecError> {
        let key = self.declarations.key(R::TYPE, id);
        if let Some(row) = self.alive.get(&key) {
            let record = StoredRecord::new(&self.declarations, &self.scope, row);
            return R::decode(&record).map(Named::Alive);
        }
        if self.dead.contains(&key) {
            return Ok(Named::Dead);
        }
        if self.foreign.contains(&key) {
            return Ok(Named::Foreign);
        }
        Ok(Named::Unknown)
    }

    pub fn records<R: GymRecord>(&self) -> Result<Vec<R>, CodecError> {
        let type_id = self.declarations.type_decl(R::TYPE).id();
        let rows = self.alive.iter().filter(|(key, _)| key.type_id() == type_id);
        rows.map(|(_, row)| R::decode(&StoredRecord::new(&self.declarations, &self.scope, row)))
            .collect()
    }

    // A workout with the sets read of it.
    pub fn logged_workout(&self, id: &WorkoutId) -> Result<Named<LoggedWorkout>, CodecError> {
        match self.named::<Workout>(id.as_str())? {
            Named::Alive(workout) => {
                let mut sets = self.records::<LoggedSet>()?;
                sets.retain(|set| set.workout() == id);
                Ok(Named::Alive(LoggedWorkout::new(workout, sets)))
            }
            Named::Dead => Ok(Named::Dead),
            Named::Foreign => Ok(Named::Foreign),
            Named::Unknown => Ok(Named::Unknown),
        }
    }

    // The workouts read that are open, each with the sets read of it.
    pub fn open_workouts(&self) -> Result<Vec<LoggedWorkout>, CodecError> {
        let mut workouts = self.records::<Workout>()?;
        workouts.retain(Workout::is_open);
        let sets = self.records::<LoggedSet>()?;

        let logged = workouts.into_iter().map(|workout| {
            let own_sets = sets.iter().filter(|set| set.workout() == workout.id());
            let own_sets = own_sets.cloned().collect();
            LoggedWorkout::new(workout, own_sets)
        });
        Ok(logged.collect())
    }

    pub fn finished_workouts(&self) -> Result<Vec<Workout>, CodecError> {
        let mut workouts = self.records::<Workout>()?;
        workouts.retain(|workout| !workout.is_open());
        Ok(workouts)
    }

    pub fn movements<'s>(&self, seeds: &'s Seeds) -> Result<Movements<'s>, CodecError> {
        Ok(Movements::new(seeds, self.records()?, self.records()?))
    }

    // Everything read, as the rules take it.
    pub fn rows<'s>(&self, seeds: &'s Seeds) -> Result<Rows<'s>, CodecError> {
        let rows = Rows::new(self.movements(seeds)?)
            .with_routines(self.records()?)
            .with_creations(self.records()?)
            .with_workouts(self.records()?)
            .with_sets(self.records()?)
            .with_routine_proposals(self.records()?)
            .with_workout_proposals(self.records()?)
            .with_messages(self.records()?);
        Ok(rows)
    }
}
