use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::{BodyError, FrameFault};
use crate::model::confirmed_row::ConfirmedRow;
use crate::model::cursor_rec::CursorRec;
use crate::model::scope_records::{KnownScope, SpentId};
use crate::store::entity::Entity;
use crate::store::key::{Handle, Holder, Table};
use crate::store::slice::{Answered, Slice};

// The scopes that hold a body their type does not read and the server gives again, each in the replica that follows it, and the tables such a body was met in, by the law's names. It says nothing of any body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadScopes {
    scopes: BTreeSet<(Handle, ScopeRef)>,
    tables: BTreeSet<&'static str>,
}

impl UnreadScopes {
    const NO_SCOPES: FrameFault =
        FrameFault::shape("args.scopes", "a replica's handle and a scope each");
    const NO_TABLES: FrameFault = FrameFault::shape("args.tables", "tables the server holds too");

    // What stands behind an error an evaluation ended at: each scope of which its slice brought such a body, so that one forgetting lets go of them all. None where nobody else holds the body, or where its key names no scope.
    pub(crate) fn behind(error: &BodyError, registry: &Registry, loaded: &Slice) -> Option<Self> {
        match error.table().holder() {
            Holder::Server => {}
            Holder::Nothing | Holder::Notice | Holder::Product => return None,
        }

        let mut scopes = BTreeSet::new();
        let mut tables = BTreeSet::new();
        for body in loaded.answered().iter().flat_map(Answered::bodies) {
            let key = body.key();
            let read = match key.table() {
                Table::ConfirmedRow => ConfirmedRow::read(body, &[], registry).map(|_| ()),
                Table::SpentId => SpentId::read(body, &[], registry).map(|_| ()),
                Table::CursorRec => CursorRec::read(body, &[], registry).map(|_| ()),
                Table::KnownScope => KnownScope::read(body, &[], registry).map(|_| ()),
                Table::DeviceMeta
                | Table::ReplicaMeta
                | Table::OutboxEntry
                | Table::Notice
                | Table::DeviceRow
                | Table::ReversibleAct
                | Table::InverseRequest
                | Table::CancellationReceipt => continue,
            };
            if read.is_ok() {
                continue;
            }
            let (Ok(handle), Ok(scope)) = (key.handle(), key.scope(1)) else {
                continue;
            };

            // A row a boot had staged is named by the table the law keeps it in.
            let cursor = loaded.body(&CursorRec::key(&handle, &scope));
            let cursor = cursor.and_then(|cursor| CursorRec::read(cursor, &[], registry).ok());
            tables.insert(match (key.table(), cursor) {
                (Table::ConfirmedRow, Some(cursor)) => cursor.rows_table(key),
                (table, _) => table.name(),
            });
            scopes.insert((handle, scope));
        }

        (!scopes.is_empty()).then_some(Self { scopes, tables })
    }

    // As the forgetting of them is asked for: what `canonical` wrote.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["scopes", "tables"]));
        let members = members.ok_or(FrameFault::shape("args", "scopes and tables"))?;

        let scope = |named: &Json| {
            let named = named.as_array()?;
            let [handle, scope] = named else {
                return None;
            };
            let handle = Handle::new(&ReplicaId::new(handle.as_str()?).ok()?);
            Some((handle, ScopeRef::new(scope.as_str()?).ok()?))
        };
        let scopes = members.get("scopes").and_then(Json::as_array).ok_or(Self::NO_SCOPES)?;
        let scopes = scopes.iter().map(scope).collect::<Option<BTreeSet<(Handle, ScopeRef)>>>();

        let known = Table::followed().map(Table::name).into_iter().chain([CursorRec::STAGING]);
        let known: Vec<&'static str> = known.collect();
        let table = |named: &Json| {
            let named = named.as_str()?;
            known.iter().find(|table| **table == named).copied()
        };
        let tables = members.get("tables").and_then(Json::as_array).ok_or(Self::NO_TABLES)?;
        let tables = tables.iter().map(table).collect::<Option<BTreeSet<&'static str>>>();

        Ok(Self {
            scopes: scopes.ok_or(Self::NO_SCOPES)?,
            tables: tables.ok_or(Self::NO_TABLES)?,
        })
    }

    pub fn scopes(&self) -> &BTreeSet<(Handle, ScopeRef)> {
        &self.scopes
    }

    pub fn tables(&self) -> &BTreeSet<&'static str> {
        &self.tables
    }

    pub fn canonical(&self) -> Canonical {
        let scopes = self.scopes.iter().map(|(handle, scope)| {
            let named = [handle.as_str(), &scope.to_string()].map(|text| Json::String(text.into()));
            Json::Array(named.into())
        });
        let tables = self.tables.iter().map(|table| Json::String((*table).into()));

        let args = ObjectBuilder::new()
            .json("scopes", Json::Array(scopes.collect()))
            .json("tables", Json::Array(tables.collect()));
        Canonical::new(&args.object())
    }
}
