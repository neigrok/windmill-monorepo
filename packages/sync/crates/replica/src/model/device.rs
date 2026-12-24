use std::collections::BTreeMap;

use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ReplicaId, ScopeRef};
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::{Json, Object};

use crate::errors::{BodyError, DeviceError};
use crate::model::confirmed_row::ConfirmedRow;
use crate::model::cursor_rec::{CursorRec, Tally};
use crate::model::device_meta::DeviceMeta;
use crate::model::device_row::DeviceRow;
use crate::model::notice::Notice;
use crate::model::outbox_entry::OutboxEntry;
use crate::model::replica_meta::{ReplicaMeta, ReplicaState};
use crate::model::scope_records::{KnownScope, SpentId};
use crate::store::batch::Batch;
use crate::store::body::Body;
use crate::store::key::{Handle, KeyPart, RowSet, Table};

// One replica's tables, as a store holds them: each record by itself, the rows of every row set together.
#[derive(Clone, Debug)]
pub struct ReplicaTables {
    meta: ReplicaMeta,
    cursors: Vec<CursorRec>,
    confirmed: Vec<ConfirmedRow>,
    spent_ids: Vec<SpentId>,
    known: Vec<KnownScope>,
    outbox: Vec<OutboxEntry>,
    notices: Vec<Notice>,
    device_rows: Vec<DeviceRow>,
}

// A whole local database in the corpus's canonical form, which the proof seeds a store from and reads one back into.
#[derive(Clone, Debug)]
pub struct Device {
    meta: DeviceMeta,
    replicas: Vec<ReplicaTables>,
}

impl Device {
    // The generations a seeded device gives a scope's row sets: its current rows, and a boot's staging.
    const CURRENT: u64 = 0;
    const STAGING: u64 = 1;

    // A canonical device as entities. Each replica's handle is its id, as if the replica was created with it.
    pub fn decode(device: &Json, registry: &Registry) -> Result<Self, DeviceError> {
        // A part of the device that is absent is empty.
        fn members<'j>(
            place: &str,
            part: Option<&'j Json>,
        ) -> Result<&'j [(Box<str>, Json)], DeviceError> {
            match part {
                Some(Json::Object(object)) => Ok(object.members()),
                Some(_) => Err(DeviceError::shape(place, "an object")),
                None => Ok(&[]),
            }
        }
        fn items<'j>(place: &str, part: Option<&'j Json>) -> Result<&'j [Json], DeviceError> {
            match part {
                Some(Json::Array(items)) => Ok(items),
                Some(_) => Err(DeviceError::shape(place, "a list")),
                None => Ok(&[]),
            }
        }
        let shape = DeviceError::shape;
        let scope =
            |place: &str, text: &str| ScopeRef::new(text).map_err(|_| shape(place, "a scope"));

        let meta = match device.get("meta") {
            Some(meta) => DeviceMeta::new(meta)?,
            None => DeviceMeta::default(),
        };

        let mut replicas = Vec::new();
        for replica in items("replicas", device.get("replicas"))? {
            for part in ["journal", "inverses", "cancellations"] {
                if replica.get(part).is_some() {
                    return Err(DeviceError::UndoTable { part });
                }
            }

            let law = replica.get("meta").ok_or(shape("a replica's meta", "present"))?;
            let id =
                law.get("replica").and_then(Json::as_str).and_then(|id| ReplicaId::new(id).ok());
            let handle = Handle::new(&id.ok_or(shape("meta.replica", "a replica id"))?);
            let meta = ReplicaMeta::new(handle.clone(), law)?;

            // Each row goes through the one method that moves a digest and a count, so a seeded tally is never set by hand.
            let mut confirmed = Vec::new();
            let mut tallies: BTreeMap<(String, u64), Tally> = BTreeMap::new();
            let staged = members("staging", replica.get("staging"))?;
            let sets = members("confirmed", replica.get("confirmed"))?
                .iter()
                .map(|(scope, rows)| (scope, Self::CURRENT, Some(rows)))
                .chain(staged.iter().map(|(scope, set)| (scope, Self::STAGING, set.get("rows"))));
            for (scope_text, generation, rows) in sets {
                let row_set =
                    RowSet::new(handle.clone(), scope("a row set", scope_text)?, generation);
                let tally = tallies.entry((scope_text.to_string(), generation));
                let tally = tally.or_insert_with(|| Tally::new(generation));

                for row in items("a scope's rows", rows)? {
                    let row = ConfirmedRow::new(row_set.clone(), registry, row)?;
                    *tally = tally.clone().confirmed(None, Some(&row));
                    confirmed.push(row);
                }
            }

            let mut cursors = Vec::new();
            for (scope_text, law) in members("cursors", replica.get("cursors"))? {
                let current = tallies.remove(&(scope_text.to_string(), Self::CURRENT));
                let current = current.unwrap_or(Tally::new(Self::CURRENT));
                let staging = tallies.remove(&(scope_text.to_string(), Self::STAGING));

                let staged_set = staged.iter().find(|(staged_scope, _)| staged_scope == scope_text);
                let staged_digest = staged_set.and_then(|(_, set)| set.get("digest"));
                let digests = [
                    (law.get("digest"), Some(&current)),
                    (staged_digest, staging.as_ref()),
                ];
                for (stated, tally) in digests {
                    let stated = stated.and_then(Json::as_str);
                    let summed = tally.map(|tally| tally.digest().to_string());
                    if stated != summed.as_deref() {
                        return Err(DeviceError::Digest {
                            scope: scope_text.clone(),
                            stated: stated.unwrap_or_default().into(),
                            summed: summed.unwrap_or_default().into(),
                        });
                    }
                }

                let scope = scope("a cursor's scope", scope_text)?;
                cursors.push(CursorRec::new(
                    handle.clone(),
                    scope,
                    law,
                    current,
                    staging,
                )?);
            }
            if let Some(((scope, _), _)) =
                tallies.into_iter().find(|(_, tally)| *tally != Tally::new(tally.generation()))
            {
                return Err(DeviceError::RowsWithoutCursor {
                    scope: scope.into(),
                });
            }

            let mut spent_ids = Vec::new();
            for (scope_text, spent) in members("spentIds", replica.get("spentIds"))? {
                for spent in items("a scope's spent ids", Some(spent))? {
                    let scope = scope("a spent id's scope", scope_text)?;
                    spent_ids.push(SpentId::new(handle.clone(), scope, spent)?);
                }
            }
            let mut known = Vec::new();
            for (scope_text, kind) in members("known", replica.get("known"))? {
                let scope = scope("a known scope", scope_text)?;
                known.push(KnownScope::new(handle.clone(), scope, kind)?);
            }

            let mut outbox = Vec::new();
            for entry in items("outbox", replica.get("outbox"))? {
                outbox.push(OutboxEntry::new(handle.clone(), registry, entry)?);
            }
            let mut notices = Vec::new();
            for (position, notice) in items("notices", replica.get("notices"))?.iter().enumerate() {
                notices.push(Notice::new(
                    handle.clone(),
                    position as u64,
                    registry,
                    notice,
                )?);
            }
            let mut device_rows = Vec::new();
            for (product, rows) in members("device", replica.get("device"))? {
                for (key, value) in members("a product's device rows", Some(rows))? {
                    device_rows.push(DeviceRow::new(handle.clone(), product, key, value.clone()));
                }
            }

            replicas.push(ReplicaTables {
                meta,
                cursors,
                confirmed,
                spent_ids,
                known,
                outbox,
                notices,
                device_rows,
            });
        }

        let named = device.get("active").and_then(Json::as_str);
        let decoded = Self { meta, replicas };
        let by_state = decoded.active().map(ReplicaId::as_str);
        if named != by_state {
            return Err(DeviceError::Active {
                named: named.unwrap_or_default().into(),
                by_state: by_state.map(Box::from),
            });
        }

        Ok(decoded)
    }

    // A device from the bodies a store holds, and from nothing else: what a seeded store gives back.
    pub fn read(bodies: &[Body], registry: &Registry) -> Result<Self, BodyError> {
        let table = |table: Table| bodies.iter().filter(move |body| body.key().table() == table);
        let meta = match table(Table::DeviceMeta).next() {
            Some(body) => DeviceMeta::decode(body)?,
            None => DeviceMeta::default(),
        };

        let mut replicas = Vec::new();
        for body in table(Table::ReplicaMeta) {
            let meta = ReplicaMeta::decode(body)?;
            let handle = KeyPart::text(meta.handle().as_str());
            let own =
                |of: Table| table(of).filter(|body| body.key().parts().first() == Some(&handle));

            let mut halves: Vec<Body> = own(Table::OutboxEntry).cloned().collect();
            halves.sort_by(|a, b| a.key().cmp(b.key()));
            let entries = halves.chunk_by(|a, b| a.key().parts()[..2] == b.key().parts()[..2]);
            let outbox = entries.map(|halves| OutboxEntry::decode(halves, registry));

            replicas.push(ReplicaTables {
                meta,
                cursors: own(Table::CursorRec).map(CursorRec::decode).collect::<Result<_, _>>()?,
                confirmed: own(Table::ConfirmedRow)
                    .map(|body| ConfirmedRow::decode(body, registry))
                    .collect::<Result<_, _>>()?,
                spent_ids: own(Table::SpentId).map(SpentId::decode).collect::<Result<_, _>>()?,
                known: own(Table::KnownScope).map(KnownScope::decode).collect::<Result<_, _>>()?,
                outbox: outbox.collect::<Result<_, _>>()?,
                notices: own(Table::Notice)
                    .map(|body| Notice::decode(body, registry))
                    .collect::<Result<_, _>>()?,
                device_rows: own(Table::DeviceRow)
                    .map(DeviceRow::decode)
                    .collect::<Result<_, _>>()?,
            });
        }

        Ok(Self { meta, replicas })
    }

    // The active replica as the law names it: the bound one while an account is signed in, and otherwise the anon one.
    pub fn active(&self) -> Option<&ReplicaId> {
        let in_state = |state: ReplicaState| {
            let mut metas = self.replicas.iter().map(|replica| &replica.meta);
            metas.find(|meta| meta.state() == state).map(ReplicaMeta::replica)
        };
        in_state(ReplicaState::Bound).or_else(|| in_state(ReplicaState::Anon))
    }

    // Every record of the device, put as a decision would put it.
    pub fn seed(&self, batch: &mut Batch) {
        batch.put(&self.meta);

        for replica in &self.replicas {
            batch.put(&replica.meta);
            replica.cursors.iter().for_each(|cursor| batch.put(cursor));
            replica.confirmed.iter().for_each(|row| batch.put(row));
            replica.spent_ids.iter().for_each(|spent| batch.put(spent));
            replica.known.iter().for_each(|known| batch.put(known));
            replica.outbox.iter().for_each(|entry| batch.put(entry));
            replica.notices.iter().for_each(|notice| batch.put(notice));
            replica.device_rows.iter().for_each(|row| batch.put(row));
        }
    }

    // The corpus's form: the bodies without search keys and tallies, each entry's halves joined, absent parts left out.
    pub fn canonical(&self) -> Canonical {
        let mut device = ObjectWriter::new();
        if let Some(active) = self.active() {
            device.str("active", active.as_str());
        }
        if !self.meta.is_empty() {
            device.canonical("meta", &self.meta.canonical());
        }

        let mut replicas: Vec<&ReplicaTables> = self.replicas.iter().collect();
        replicas.sort_by_key(|replica| replica.meta.replica().as_str());
        let mut written = device.array("replicas");
        replicas.iter().for_each(|replica| written.canonical(&replica.canonical()));
        drop(written);

        device.finish()
    }
}

impl ReplicaTables {
    // One replica of the corpus's device: each table that holds something, as the README orders it.
    pub fn canonical(&self) -> Canonical {
        let mut replica = ObjectWriter::new();

        // One table's records by scope, each scope's by type and then id: the order the corpus gives records.
        let by_scope = |records: Vec<(&ScopeRef, &str, &RecordId, Canonical)>| {
            let mut scopes: BTreeMap<String, BTreeMap<(Box<str>, Canonical), Canonical>> =
                BTreeMap::new();
            for (scope, type_name, id, record) in records {
                let order = (type_name.into(), id.canonical().clone());
                scopes.entry(scope.to_string()).or_default().insert(order, record);
            }
            scopes
        };

        // The row sets a cursor names: its scope's current rows, and beside them a boot's staging.
        let current: Vec<(&ScopeRef, &Tally)> =
            self.cursors.iter().map(|cursor| (cursor.scope(), cursor.current())).collect();
        let staging =
            self.cursors.iter().filter_map(|cursor| Some((cursor.scope(), cursor.staging()?)));
        let mut staging: Vec<(&ScopeRef, &Tally)> = staging.collect();
        staging.sort_by_key(|(scope, _)| scope.to_string());

        let rows = |sets: &[(&ScopeRef, &Tally)]| {
            let rows = self.confirmed.iter().filter(|row| {
                let row_set = row.row_set();
                sets.iter().any(|(scope, tally)| {
                    *scope == row_set.scope() && tally.generation() == row_set.generation()
                })
            });
            let rows = rows.map(|row| {
                (
                    row.row_set().scope(),
                    row.type_name(),
                    row.id(),
                    row.canonical(),
                )
            });
            by_scope(rows.collect())
        };

        let confirmed = rows(&current);
        if !confirmed.is_empty() {
            let mut part = replica.object("confirmed");
            for (scope, rows) in &confirmed {
                let mut list = part.array(scope);
                rows.values().for_each(|row| list.canonical(row));
            }
        }

        if !self.cursors.is_empty() {
            let mut cursors: Vec<&CursorRec> = self.cursors.iter().collect();
            cursors.sort_by_key(|cursor| cursor.scope().to_string());
            let mut part = replica.object("cursors");
            cursors.iter().for_each(|cursor| {
                part.canonical(&cursor.scope().to_string(), &cursor.canonical())
            });
        }

        if !self.device_rows.is_empty() {
            let mut rows: Vec<&DeviceRow> = self.device_rows.iter().collect();
            rows.sort_by(|a, b| {
                let products = Object::compare_keys(a.product(), b.product());
                products.then_with(|| Object::compare_keys(a.key(), b.key()))
            });
            let mut part = replica.object("device");
            for product in rows.chunk_by(|a, b| a.product() == b.product()) {
                let mut of_product = part.object(product[0].product());
                product.iter().for_each(|row| of_product.canonical(row.key(), &row.canonical()));
            }
        }

        if !self.known.is_empty() {
            let mut known: Vec<&KnownScope> = self.known.iter().collect();
            known.sort_by_key(|known| known.scope().to_string());
            let mut part = replica.object("known");
            known
                .iter()
                .for_each(|known| part.canonical(&known.scope().to_string(), &known.canonical()));
        }

        replica.canonical("meta", &self.meta.canonical());

        if !self.notices.is_empty() {
            let mut notices: Vec<&Notice> = self.notices.iter().collect();
            notices.sort_by_key(|notice| notice.position());
            let mut part = replica.array("notices");
            notices.iter().for_each(|notice| part.canonical(&notice.canonical()));
        }

        if !self.outbox.is_empty() {
            let mut outbox: Vec<&OutboxEntry> = self.outbox.iter().collect();
            outbox.sort_by_key(|entry| entry.commit_order());
            let mut part = replica.array("outbox");
            outbox.iter().for_each(|entry| part.canonical(&entry.canonical()));
        }

        let spent = self.spent_ids.iter();
        let spent = spent.map(|spent| {
            (
                spent.scope(),
                spent.type_name(),
                spent.id(),
                spent.canonical(),
            )
        });
        let spent = by_scope(spent.collect());
        if !spent.is_empty() {
            let mut part = replica.object("spentIds");
            for (scope, ids) in &spent {
                let mut list = part.array(scope);
                ids.values().for_each(|spent| list.canonical(spent));
            }
        }

        let staged = rows(&staging);
        if !staging.is_empty() {
            let mut part = replica.object("staging");
            for (scope, tally) in &staging {
                let scope = scope.to_string();
                let mut set = part.object(&scope);
                set.str("digest", &tally.digest().to_string());
                let mut list = set.array("rows");
                staged.get(&scope).into_iter().flatten().for_each(|(_, row)| list.canonical(row));
            }
        }

        replica.finish()
    }
}
