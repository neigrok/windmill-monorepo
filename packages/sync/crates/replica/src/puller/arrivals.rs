use sync_core::digest::Digest;
use sync_core::id::ScopeRef;
use sync_core::json::Json;
use sync_core::stamp::Stamp;

use crate::errors::{BodyError, Stopped};
use crate::model::confirmed_row::ConfirmedRow;
use crate::model::cursor_rec::{CursorRec, DigestCheck};
use crate::model::replica_meta::ReplicaState;
use crate::model::scope_records::KnownKind;
use crate::outcome::Telemetry;
use crate::puller::governed::Governed;
use crate::sender::work::Work;
use crate::store::key::RowSet;
use crate::store::slice::SliceReader;

// What the server tells of a scope, taken into the work, whichever way it came: in a page the replica asked for, or in a frame the server sent of itself.
#[derive(Debug)]
pub struct Arrivals<'a, 'w> {
    work: &'a mut Work<'w>,
}

impl<'a, 'w> Arrivals<'a, 'w> {
    pub fn new(work: &'a mut Work<'w>) -> Self {
        Self { work }
    }

    // Some rows of a scope: the replica's clock moves past all they say, and what the server took in a scope a dead row ended has nothing more to come.
    pub(crate) fn take_rows(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        rows: &[Json],
    ) -> Result<(), Stopped> {
        for ended in self.work.followed_mut().receive(reader, scope, rows)? {
            self.work.end_scope(reader, &ended)?;
        }

        let row_set = RowSet::new(self.work.meta().handle().clone(), scope.clone(), 0);
        let registry = self.work.registry();
        let rows = rows.iter().map(|row| ConfirmedRow::new(row_set.clone(), registry, row));
        let rows = rows.collect::<Result<Vec<ConfirmedRow>, BodyError>>()?;
        let stamps: Vec<Stamp> = rows.iter().flat_map(ConfirmedRow::stamps).collect();
        self.work.observe(&stamps);
        Ok(())
    }

    // At the scope's head its rows are held against the server's by their digest. It answers whether the scope is to be read anew.
    pub(crate) fn check_digest(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        seq: u64,
        digest: Digest,
        app_version: &str,
    ) -> Result<bool, Stopped> {
        let cursor = self.work.followed().find_cursor(reader, scope)?;
        let Some(cursor) = cursor.filter(|cursor| cursor.stands_at(seq)) else {
            return Ok(false);
        };

        let (checked, check) = cursor.checked(digest, app_version);
        let reset = checked.cursor().is_none();
        self.work.followed_mut().put_cursor(checked);
        if check == DigestCheck::Mismatched {
            let kind = match scope {
                ScopeRef::Product(_) | ScopeRef::Device(_) => "product",
                ScopeRef::Tree(_) => "tree",
                ScopeRef::Overlay(_) => "overlay",
            };
            self.work.report(Telemetry::DigestMismatch { kind, seq });
        }
        Ok(reset)
    }

    // The server says a scope is no more, or that it finds none. It answers the scopes that ended, a tree's overlay with it. None ends where the replica knows better: a product's scope never does, and a tree whose record the replica holds alive, or is about to send, is there or soon will be, since the word was written before that reached the server.
    pub(crate) fn end(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        kind: KnownKind,
    ) -> Result<Vec<ScopeRef>, Stopped> {
        let (ScopeRef::Tree(tree) | ScopeRef::Overlay(tree)) = scope else {
            return Ok(Vec::new());
        };
        if let (KnownKind::NotFound, Some(governed)) =
            (kind, Governed::new(self.work.registry(), scope))
            && (governed.awaits_create(self.work, reader)?
                || governed.is_alive(self.work, reader)?)
        {
            return Ok(Vec::new());
        }

        let overlay = match (scope, self.work.meta().state()) {
            (ScopeRef::Tree(_), ReplicaState::Bound(_)) => Some(ScopeRef::Overlay(tree.clone())),
            (_, _) => None,
        };
        let ended: Vec<ScopeRef> = [scope.clone()].into_iter().chain(overlay).collect();
        for scope in &ended {
            if self.work.followed().find_known(reader, scope)? != Some(KnownKind::Gone) {
                self.work.followed_mut().learn(scope, kind);
            }
            self.work.followed_mut().forget(scope);
            self.work.end_scope(reader, scope)?;
        }
        Ok(ended)
    }
}
