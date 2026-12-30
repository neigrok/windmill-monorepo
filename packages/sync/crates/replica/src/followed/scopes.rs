use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;
use sync_core::stamp::Stamp;

use crate::errors::{BodyError, Stopped};
use crate::model::confirmed_row::ConfirmedRow;
use crate::model::cursor_rec::CursorRec;
use crate::model::references::RecordName;
use crate::model::scope_records::{KnownKind, KnownScope, SpentId};
use crate::outcome::StoreChange;
use crate::store::batch::Batch;
use crate::store::body::Body;
use crate::store::entity::Entity;
use crate::store::key::{Handle, Key, Table};
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Found, SliceReader};

// What a replica holds of its server, as the steps of one decision leave it so far: the cursor of each scope, the rows and the spent ids that came, and which scopes are known to be no more. A step reads what an earlier one left before it asks the store.
#[derive(Debug)]
pub struct Followed<'r> {
    registry: &'r Registry,
    handle: Handle,
    cursors: BTreeMap<ScopeRef, CursorRec>,
    rows: BTreeMap<Key, Option<ConfirmedRow>>,
    spent: BTreeMap<Key, SpentId>,
    known: BTreeMap<ScopeRef, Option<KnownScope>>,
    // The scopes of which nothing is held any more, and the rows no view reads that go with this decision.
    forgotten: BTreeSet<ScopeRef>,
    swept: BTreeSet<Key>,
    // The records whose rows moved where a view reads them, and the scopes that were replaced whole.
    moved: Vec<(ScopeRef, RecordName)>,
    replaced: BTreeSet<ScopeRef>,
    // The scopes of which it moved whether all of them is here.
    arrived: BTreeSet<ScopeRef>,
}

impl<'r> Followed<'r> {
    pub fn new(registry: &'r Registry, handle: Handle) -> Self {
        Self {
            registry,
            handle,
            cursors: BTreeMap::new(),
            rows: BTreeMap::new(),
            spent: BTreeMap::new(),
            known: BTreeMap::new(),
            forgotten: BTreeSet::new(),
            swept: BTreeSet::new(),
            moved: Vec::new(),
            replaced: BTreeSet::new(),
            arrived: BTreeSet::new(),
        }
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub(crate) fn find_cursor(
        &self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
    ) -> Result<Option<CursorRec>, Stopped> {
        if let Some(cursor) = self.cursors.get(scope) {
            return Ok(Some(cursor.clone()));
        }
        if self.forgotten.contains(scope) {
            return Ok(None);
        }

        match reader.find(&CursorRec::key(&self.handle, scope)) {
            Found::Body(cursor) => Ok(Some(CursorRec::read(cursor, &[], self.registry)?)),
            Found::Absent => Ok(None),
            Found::Lacking => Err(Stopped::Lacking),
        }
    }

    pub fn put_cursor(&mut self, cursor: CursorRec) {
        self.cursors.insert(cursor.scope().clone(), cursor);
    }

    pub(crate) fn find_known(
        &self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
    ) -> Result<Option<KnownKind>, Stopped> {
        if let Some(known) = self.known.get(scope) {
            return Ok(known.as_ref().map(KnownScope::kind));
        }

        match reader.find(&KnownScope::key(&self.handle, scope)) {
            Found::Body(known) => Ok(Some(KnownScope::read(known, &[], self.registry)?.kind())),
            Found::Absent => Ok(None),
            Found::Lacking => Err(Stopped::Lacking),
        }
    }

    // A scope is known to be no more, or not to be found. What was known of it before stands where it was known gone, whose end is final.
    pub fn learn(&mut self, scope: &ScopeRef, kind: KnownKind) {
        let known = KnownScope::learned(self.handle.clone(), scope.clone(), kind);
        self.known.insert(scope.clone(), Some(known));
        self.arrived.insert(scope.clone());
    }

    pub fn unlearn(&mut self, scope: &ScopeRef) {
        self.known.insert(scope.clone(), None);
        self.arrived.insert(scope.clone());
    }

    // The birth the server gave a record of a scope: its row's, or its spent id's.
    pub(crate) fn find_birth(
        &self,
        reader: &mut SliceReader<'_>,
        cursor: &CursorRec,
        name: &RecordName,
    ) -> Result<Option<Stamp>, Stopped> {
        let row = ConfirmedRow::key(&cursor.row_set(), name.type_name(), name.id());
        let row = match self.rows.get(&row) {
            Some(row) => row.clone(),
            None => match reader.find(&row) {
                Found::Body(row) => Some(ConfirmedRow::read(row, &[], self.registry)?),
                Found::Absent => None,
                Found::Lacking => return Err(Stopped::Lacking),
            },
        };
        let spent = SpentId::key(&self.handle, cursor.scope(), name.type_name(), name.id());
        let spent = match self.spent.get(&spent) {
            Some(spent) => Some(spent.born()),
            None => match reader.find(&spent) {
                Found::Body(spent) => Some(SpentId::read(spent, &[], self.registry)?.born()),
                Found::Absent => None,
                Found::Lacking => return Err(Stopped::Lacking),
            },
        };

        let row_born = row.as_ref().and_then(ConfirmedRow::row);
        let row_born = row_born.and_then(|row| row.record().lattices().born());
        Ok(row_born.map(|born| born.stamp()).or(spent))
    }

    // Rows of a page, whole and in its order, into the rows a view reads or into a boot's staging. A row older than the one held is passed over, a dead one deletes, and of a derived type leaves its id spent. It answers the trees and the overlays whose governing record came dead: known gone from here on.
    pub(crate) fn receive(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        rows: &[Json],
    ) -> Result<Vec<ScopeRef>, Stopped> {
        let cursor = self.find_cursor(reader, scope)?;
        let mut cursor =
            cursor.unwrap_or_else(|| CursorRec::unpulled(self.handle.clone(), scope.clone()));
        let staging = cursor.staging_set();
        let staged = staging.is_some();
        let row_set = staging.unwrap_or_else(|| cursor.row_set());

        let rows = rows.iter().map(|row| ConfirmedRow::new(row_set.clone(), self.registry, row));
        let rows = rows.collect::<Result<Vec<ConfirmedRow>, BodyError>>()?;

        // Everything the rows meet is asked for before any of it is read, so one load brings it.
        let mut held = Vec::new();
        for row in &rows {
            let key = ConfirmedRow::key(&row_set, row.type_name(), row.id());
            held.push(reader.find(&key));
        }
        for governed in rows.iter().flat_map(ConfirmedRow::governed) {
            reader.find(&KnownScope::key(&self.handle, &governed));
        }

        let mut ended = Vec::new();
        for (row, held) in rows.into_iter().zip(held) {
            let key = ConfirmedRow::key(&row_set, row.type_name(), row.id());
            let previous = match (self.rows.get(&key), held) {
                (Some(written), _) => written.clone(),
                (None, Found::Body(body)) => Some(ConfirmedRow::read(body, &[], self.registry)?),
                (None, Found::Absent) => None,
                (None, Found::Lacking) => return Err(Stopped::Lacking),
            };
            if previous.as_ref().is_some_and(|previous| row.seq() < previous.seq()) {
                continue;
            }

            for governed in row.governed() {
                match (row.is_alive(), self.find_known(reader, &governed)?) {
                    (false, _) => {
                        self.learn(&governed, KnownKind::Gone);
                        ended.push(governed);
                    }
                    (true, Some(KnownKind::NotFound)) => self.unlearn(&governed),
                    (true, Some(KnownKind::Gone) | None) => {}
                }
            }
            if let Some(spent) = SpentId::left_by(&row) {
                let key = SpentId::key(&self.handle, scope, spent.type_name(), spent.id());
                self.spent.insert(key, spent);
            }

            let written = row.is_alive().then_some(row.clone());
            cursor = cursor.received(staged, previous.as_ref(), written.as_ref());
            if !staged && previous != written {
                let name = RecordName::new(row.type_name(), row.id().clone());
                self.moved.push((scope.clone(), name));
            }
            self.rows.insert(key, written);
        }

        self.put_cursor(cursor.left_behind());
        Ok(ended)
    }

    // Whether a view reads any row of a scope, which decides where a boot of it puts its own.
    pub(crate) fn holds_rows(
        reader: &mut SliceReader<'_>,
        cursor: &CursorRec,
    ) -> Result<bool, Stopped> {
        let first = KeySet::row_set(&cursor.row_set());
        let first = Selection::first(first, 1, Direction::Ascending);
        let met = reader.select(&first).ok_or(Stopped::Lacking)?;
        Ok(!met.is_empty())
    }

    // All of a scope is here for the first time.
    pub fn arrive(&mut self, scope: &ScopeRef) {
        self.arrived.insert(scope.clone());
    }

    pub fn arrived(&self) -> Vec<ScopeRef> {
        self.arrived.iter().cloned().collect()
    }

    // Every record of a scope may be drawn otherwise: a boot's rows took the place of those a view read.
    pub fn replace(&mut self, scope: &ScopeRef) {
        self.replaced.insert(scope.clone());
    }

    // The next few rows of a set no view reads are deleted, and once none is left the set is let go. Whether anything was done says whether to come again.
    pub(crate) fn sweep(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        most: usize,
    ) -> Result<bool, Stopped> {
        let Some(cursor) = self.find_cursor(reader, scope)? else {
            return Ok(false);
        };
        let Some(leaving) = cursor.leaving_set() else {
            return Ok(false);
        };

        let rows = Selection::first(KeySet::row_set(&leaving), most, Direction::Ascending);
        let rows = reader.select(&rows).ok_or(Stopped::Lacking)?;
        if rows.len() < most {
            self.put_cursor(cursor.swept());
        }
        self.swept.extend(rows.iter().map(Body::key).cloned());
        Ok(true)
    }

    // All a replica holds of a scope goes, whichever row set it is in, but for what is known of its end.
    pub fn forget(&mut self, scope: &ScopeRef) {
        self.cursors.remove(scope);
        self.forgotten.insert(scope.clone());
        self.replace(scope);
    }

    // The server is in another epoch, which knows none of the places the device read it to.
    pub(crate) fn rewind(&mut self, reader: &mut SliceReader<'_>) -> Result<(), Stopped> {
        let cursors = Selection::new(KeySet::replica(Table::CursorRec, &self.handle));
        let cursors = reader.select(&cursors).ok_or(Stopped::Lacking)?;
        for cursor in cursors {
            let cursor = CursorRec::read(cursor, &[], self.registry)?;
            self.put_cursor(cursor.rewound());
        }
        Ok(())
    }

    pub fn change(&self, change: StoreChange) -> StoreChange {
        let moved = self.moved.iter();
        let change = moved.fold(change, |change, (scope, name)| {
            change.with_record(scope, name)
        });
        self.replaced.iter().fold(change, StoreChange::with_scope)
    }

    pub(crate) fn offload(&self, batch: &mut Batch) {
        for scope in &self.forgotten {
            batch.delete(KeySet::scope_rows(&self.handle, scope));
            batch.delete(KeySet::scope_spent(&self.handle, scope));
        }

        let forgotten = self.forgotten.iter();
        let forgotten = forgotten.filter(|scope| !self.cursors.contains_key(*scope));
        let cursors = forgotten.map(|scope| CursorRec::key(&self.handle, scope));
        let unlearned = self.known.iter().filter(|(_, known)| known.is_none());
        let unlearned = unlearned.map(|(scope, _)| KnownScope::key(&self.handle, scope));
        let dead = self.rows.iter().filter(|(_, row)| row.is_none()).map(|(key, _)| key.clone());
        let gone = cursors.chain(unlearned).chain(dead).chain(self.swept.iter().cloned());
        let gone: BTreeSet<Key> = gone.collect();
        if !gone.is_empty() {
            batch.delete(KeySet::keys(gone));
        }

        for row in self.rows.values().flatten() {
            batch.put(row);
        }
        for spent in self.spent.values() {
            batch.put(spent);
        }
        for known in self.known.values().flatten() {
            batch.put(known);
        }
        for cursor in self.cursors.values() {
            batch.put(cursor);
        }
    }
}
