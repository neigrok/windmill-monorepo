use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;

use crate::errors::Stopped;
use crate::instance::open::Open;
use crate::model::cursor_rec::CursorRec;
use crate::model::scope_records::{KnownKind, KnownScope};
use crate::sender::work::Work;
use crate::store::entity::Entity;
use crate::store::key::{Handle, Table};
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::SliceReader;
use crate::views::subscription_set::SubscriptionSet;

// The subscription set as the store stands now, which every run of the puller begins with: what the replica holds of a scope outside it goes.
#[derive(Debug)]
pub struct Reconciled {
    set: Vec<ScopeRef>,
    // The trees and overlays that were not found, which nobody holds open and nothing queued writes: once closed, nothing needs their names on the device.
    closed: Vec<ScopeRef>,
}

impl Reconciled {
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
        open: &Open,
    ) -> Result<Self, Stopped> {
        let known = Selection::new(KeySet::replica(Table::KnownScope, handle));
        let known = reader.select(&known).ok_or(Stopped::Lacking)?;
        let held: Vec<ScopeRef> = open.scopes().into_iter().map(|held| held.scope()).collect();

        let mut unheld = Vec::new();
        for known in known {
            let known = KnownScope::read(known, &[], registry)?;
            let (ScopeRef::Tree(tree) | ScopeRef::Overlay(tree)) = known.scope() else {
                continue;
            };
            let both = [
                ScopeRef::Tree(tree.clone()),
                ScopeRef::Overlay(tree.clone()),
            ];
            if known.kind() == KnownKind::Gone || both.iter().any(|scope| held.contains(scope)) {
                continue;
            }
            unheld.push((known.scope().clone(), both));
        }

        // What still writes either scope of each is asked of the store together, and not in a round for each.
        let writing = unheld.iter().flat_map(|(_, both)| both);
        let writing = writing.map(|scope| KeySet::touching_scope(handle, scope));
        let writing = writing.map(|set| Selection::first(set, 1, Direction::Ascending));
        let writing: Vec<Selection> = writing.collect();
        let written = reader.select_all(&writing).ok_or(Stopped::Lacking)?;
        let unheld = unheld.into_iter().zip(written.chunks(2));
        let closed = unheld.filter(|(_, written)| written.iter().all(|entries| entries.is_empty()));
        let closed: Vec<ScopeRef> = closed.map(|((scope, _), _)| scope).collect();

        let set = SubscriptionSet::read_without(reader, registry, open, &closed)?;
        let set = set.ok_or(Stopped::Lacking)?.scopes().to_vec();
        Ok(Self { set, closed })
    }

    // A set its caller names, which the proof's steps do.
    pub fn new(set: Vec<ScopeRef>, closed: Vec<ScopeRef>) -> Self {
        Self { set, closed }
    }

    pub fn set(&self) -> &[ScopeRef] {
        &self.set
    }

    pub fn closed(&self) -> &[ScopeRef] {
        &self.closed
    }

    // What the replica read of a scope outside the set goes, and what the server answered of one resolves, whether or not any page of it ever came.
    pub(crate) fn apply(
        &self,
        work: &mut Work<'_>,
        reader: &mut SliceReader<'_>,
    ) -> Result<(), Stopped> {
        for scope in &self.closed {
            work.followed_mut().unlearn(scope);
        }

        let handle = work.meta().handle().clone();
        let cursors = Selection::new(KeySet::replica(Table::CursorRec, &handle));
        let cursors = reader.select(&cursors).ok_or(Stopped::Lacking)?;
        let set: BTreeSet<&ScopeRef> = self.set.iter().collect();
        for cursor in cursors {
            let cursor = CursorRec::read(cursor, &[], work.registry())?;
            if !set.contains(cursor.scope()) {
                work.followed_mut().forget(cursor.scope());
                work.covering().end_scope(reader, cursor.scope())?;
            }
        }

        work.covering().end_outside(reader, &self.set)
    }
}
