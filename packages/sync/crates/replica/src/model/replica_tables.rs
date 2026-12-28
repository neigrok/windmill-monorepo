use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::digest::Digest;
use sync_core::id::{GestureId, RecordId, ReplicaId, ScopeRef};
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::{Json, Object};

use crate::errors::{BodyError, DeviceError, KeyError};
use crate::model::cancellation_receipt::CancellationReceipt;
use crate::model::confirmed_row::ConfirmedRow;
use crate::model::cursor_rec::{CursorRec, Tally};
use crate::model::device_row::DeviceRow;
use crate::model::inverse_request::InverseRequest;
use crate::model::notice::Notice;
use crate::model::outbox_entry::{LocalId, OutboxEntry};
use crate::model::replica_meta::{ReplicaMeta, ReplicaStateName};
use crate::model::reversible_act::ReversibleAct;
use crate::model::scope_records::{KnownScope, SpentId};
use crate::model::unread::Unread;
use crate::store::body::Body;
use crate::store::entity::{Entity, Stored};
use crate::store::key::{Handle, Key, KeyPart, RowSet, Table};

// One replica's tables, as a store holds them: each record by itself, the rows of every row set together.
#[derive(Clone, Debug)]
pub struct ReplicaTables {
    handle: Handle,
    // None where the store holds no record of the replica that its type reads.
    meta: Option<ReplicaMeta>,
    cursors: Vec<CursorRec>,
    confirmed: Vec<ConfirmedRow>,
    spent_ids: Vec<SpentId>,
    known: Vec<KnownScope>,
    outbox: Vec<OutboxEntry>,
    notices: Vec<Notice>,
    device_rows: Vec<DeviceRow>,
    journal: Vec<ReversibleAct>,
    inverses: Vec<InverseRequest>,
    cancellations: Vec<CancellationReceipt>,
    // Each body of any table above that its type does not read, as stored.
    unread: Vec<Unread>,
}

impl ReplicaTables {
    // The generations a seeded replica gives a scope's row sets: its current rows, and a boot's staging.
    const CURRENT: u64 = 0;
    const STAGING: u64 = 1;

    // The tables of a replica that holds nothing yet.
    pub fn new(handle: Handle) -> Self {
        Self {
            handle,
            meta: None,
            cursors: Vec::new(),
            confirmed: Vec::new(),
            spent_ids: Vec::new(),
            known: Vec::new(),
            outbox: Vec::new(),
            notices: Vec::new(),
            device_rows: Vec::new(),
            journal: Vec::new(),
            inverses: Vec::new(),
            cancellations: Vec::new(),
            unread: Vec::new(),
        }
    }

    // One replica of a canonical device as entities. Its handle is its id, as if the replica was created with it.
    pub fn decode(replica: &Json, registry: &Registry) -> Result<Self, DeviceError> {
        // A part of the replica that is absent is empty.
        fn members<'j>(
            place: &'static str,
            part: Option<&'j Json>,
        ) -> Result<&'j [(Box<str>, Json)], DeviceError> {
            match part {
                Some(Json::Object(object)) => Ok(object.members()),
                Some(_) => Err(DeviceError::shape(place, "an object")),
                None => Ok(&[]),
            }
        }
        fn items<'j>(
            place: &'static str,
            part: Option<&'j Json>,
        ) -> Result<&'j [Json], DeviceError> {
            match part {
                Some(Json::Array(items)) => Ok(items),
                Some(_) => Err(DeviceError::shape(place, "a list")),
                None => Ok(&[]),
            }
        }
        // What names a row or a spent id, whether or not its type reads the rest of it.
        fn named(record: &Json) -> Result<(&str, RecordId), DeviceError> {
            let type_name = record.get("t").and_then(Json::as_str);
            let id = record.get("id").and_then(|id| RecordId::new(id).ok());
            let expected = "a type's name and a record id";
            type_name.zip(id).ok_or(DeviceError::shape("a record's t and id", expected))
        }
        let shape = DeviceError::shape;
        let scope = |place: &'static str, text: &str| {
            ScopeRef::new(text).map_err(|_| shape(place, "a scope"))
        };

        // A record its type does not read is kept as the device gives it, under the key the members that name it make.
        let kept =
            |key: Key, law: &Json, error: BodyError| Unread::new(key, Canonical::new(law), error);
        let gesture = |record: &Json, member: &'static str| {
            let id = record.get(member).and_then(Json::as_str);
            id.map(GestureId::new).ok_or_else(|| shape(member, "a gesture id"))
        };

        let law = replica.get("meta").ok_or(shape("a replica's meta", "present"))?;
        let id = law.get("replica").and_then(Json::as_str).and_then(|id| ReplicaId::new(id).ok());
        let handle = Handle::new(&id.ok_or(shape("meta.replica", "a replica id"))?);
        let mut tables = Self::new(handle.clone());
        match ReplicaMeta::new(handle.clone(), law) {
            Ok(meta) => tables.meta = Some(meta),
            Err(error) => tables.unread.push(kept(ReplicaMeta::key(&handle), law, error)),
        }

        // Each row goes through the one method that moves a digest and a count, so a seeded tally is never set by hand.
        let mut tallies: BTreeMap<(String, u64), Tally> = BTreeMap::new();
        // A row set that holds a row its type does not read sums to nothing: its tally keeps the digest the device states.
        let mut unsummed: BTreeSet<(String, u64)> = BTreeSet::new();
        let staged = members("staging", replica.get("staging"))?;
        let sets = members("confirmed", replica.get("confirmed"))?
            .iter()
            .map(|(scope, rows)| (scope, Self::CURRENT, Some(rows)))
            .chain(staged.iter().map(|(scope, set)| (scope, Self::STAGING, set.get("rows"))));
        for (scope_text, generation, rows) in sets {
            let row_set = RowSet::new(handle.clone(), scope("a row set", scope_text)?, generation);
            let tally = tallies.entry((scope_text.to_string(), generation));
            let tally = tally.or_insert_with(|| Tally::new(generation));

            for row in items("a scope's rows", rows)? {
                match ConfirmedRow::new(row_set.clone(), registry, row) {
                    Ok(row) => {
                        *tally = tally.clone().confirmed(None, Some(&row));
                        tables.confirmed.push(row);
                    }
                    Err(error) => {
                        let (type_name, id) = named(row)?;
                        let key = ConfirmedRow::key(&row_set, type_name, &id);
                        tables.unread.push(kept(key, row, error));
                        unsummed.insert((scope_text.to_string(), generation));
                    }
                }
            }
        }

        let cursors = members("cursors", replica.get("cursors"))?;
        for (cursor, (scope_text, law)) in cursors.iter().enumerate() {
            let staged_set = staged.iter().find(|(staged_scope, _)| staged_scope == scope_text);
            let sets = [
                (Self::CURRENT, law.get("digest")),
                (
                    Self::STAGING,
                    staged_set.and_then(|(_, set)| set.get("digest")),
                ),
            ];
            let mut stated_tallies = Vec::new();
            for (generation, stated) in sets {
                let set = (scope_text.to_string(), generation);
                let stated = stated.and_then(Json::as_str);
                let Some(tally) = tallies.remove(&set) else {
                    stated_tallies.push(None);
                    continue;
                };

                if unsummed.contains(&set) {
                    let digest = stated.and_then(|digest| Digest::parse(digest).ok());
                    let digest = digest.ok_or(shape("a row set's digest", "a scope digest"))?;
                    stated_tallies.push(Some(tally.stating(digest)));
                    continue;
                }
                let summed = tally.digest().to_string();
                if stated != Some(summed.as_str()) {
                    return Err(DeviceError::Digest { cursor });
                }
                stated_tallies.push(Some(tally));
            }
            let [current, staging] = stated_tallies.try_into().unwrap_or([None, None]);
            let current = current.unwrap_or(Tally::new(Self::CURRENT));

            let scope = scope("a cursor's scope", scope_text)?;
            match CursorRec::new(handle.clone(), scope.clone(), law, current, staging) {
                Ok(cursor) => tables.cursors.push(cursor),
                // The scope's rows stay beside a record its type does not read; rows it staged would belong to nothing.
                Err(_) if staged_set.is_some() => {
                    let generation = Self::STAGING;
                    return Err(DeviceError::RowsWithoutCursor { generation });
                }
                Err(error) => tables.unread.push(kept(CursorRec::key(&handle, &scope), law, error)),
            }
        }
        let orphaned = |(set, tally): &(&(String, u64), &Tally)| {
            **tally != Tally::new(tally.generation()) || unsummed.contains(*set)
        };
        if let Some(((_, generation), _)) = tallies.iter().find(orphaned) {
            let generation = *generation;
            return Err(DeviceError::RowsWithoutCursor { generation });
        }

        for (scope_text, spent) in members("spentIds", replica.get("spentIds"))? {
            let scope = scope("a spent id's scope", scope_text)?;
            for spent in items("a scope's spent ids", Some(spent))? {
                match SpentId::new(handle.clone(), scope.clone(), spent) {
                    Ok(spent) => tables.spent_ids.push(spent),
                    Err(error) => {
                        let (type_name, id) = named(spent)?;
                        let key = SpentId::key(&handle, &scope, type_name, &id);
                        tables.unread.push(kept(key, spent, error));
                    }
                }
            }
        }
        for (scope_text, kind) in members("known", replica.get("known"))? {
            let scope = scope("a known scope", scope_text)?;
            match KnownScope::new(handle.clone(), scope.clone(), kind) {
                Ok(known) => tables.known.push(known),
                Err(error) => {
                    tables.unread.push(kept(KnownScope::key(&handle, &scope), kind, error));
                }
            }
        }

        for entry in items("outbox", replica.get("outbox"))? {
            match OutboxEntry::new(handle.clone(), registry, entry) {
                Ok(entry) => tables.outbox.push(entry),
                // Its halves cannot be told apart without reading it: it is kept whole, as its writing alone.
                Err(error) => {
                    let local_id = entry.get("localId").and_then(Json::as_str);
                    let local_id = local_id.and_then(LocalId::parse);
                    let local_id = local_id.ok_or(shape("an entry's localId", "a local id"))?;
                    let [_, writing] = OutboxEntry::keys(&handle, &local_id);
                    tables.unread.push(kept(writing, entry, error));
                }
            }
        }
        for (position, notice) in items("notices", replica.get("notices"))?.iter().enumerate() {
            let notice = Notice::new(handle.clone(), position as u64, registry, notice);
            tables.notices.push(notice.ok_or(shape("a notice's id", "a string"))?);
        }
        for (product, rows) in members("device", replica.get("device"))? {
            for (key, value) in members("a product's device rows", Some(rows))? {
                tables.device_rows.push(DeviceRow::new(
                    handle.clone(),
                    registry,
                    product,
                    key,
                    value.clone(),
                ));
            }
        }

        for act in items("journal", replica.get("journal"))? {
            match ReversibleAct::new(handle.clone(), act) {
                Ok(act) => tables.journal.push(act),
                Err(error) => {
                    let key = ReversibleAct::key(&handle, &gesture(act, "actId")?);
                    tables.unread.push(kept(key, act, error));
                }
            }
        }
        for request in items("inverses", replica.get("inverses"))? {
            match InverseRequest::new(handle.clone(), request) {
                Ok(request) => tables.inverses.push(request),
                Err(error) => {
                    let key = InverseRequest::key(&handle, &gesture(request, "requestId")?);
                    tables.unread.push(kept(key, request, error));
                }
            }
        }
        for receipt in items("cancellations", replica.get("cancellations"))? {
            match CancellationReceipt::new(handle.clone(), receipt) {
                Ok(receipt) => tables.cancellations.push(receipt),
                Err(error) => {
                    let id = gesture(receipt, "inverseActId")?;
                    let key = CancellationReceipt::key(&handle, &id);
                    tables.unread.push(kept(key, receipt, error));
                }
            }
        }

        Ok(tables)
    }

    // A replica's tables from the bodies a store holds under its handle, and from nothing else.
    pub fn read(
        handle: Handle,
        mut bodies: Vec<Body>,
        registry: &Registry,
    ) -> Result<Self, BodyError> {
        let mut tables = Self::new(handle);

        // An entry's two bodies are read together, and every other body by itself.
        bodies.sort_by(|a, b| a.key().cmp(b.key()));
        let read_together = |a: &Body, b: &Body| {
            let entries = [a, b].map(|body| body.key().parts().get(..2));
            let of_the_outbox = [a, b].iter().all(|body| body.key().table() == Table::OutboxEntry);
            of_the_outbox && entries[0].is_some() && entries[0] == entries[1]
        };

        for bodies in bodies.chunk_by(read_together) {
            let [body, others @ ..] = bodies else {
                continue;
            };
            // Every table is read here, each entity by the one way out of a store: a table added to the layout is listed, or this does not build.
            let table = body.key().table();
            let read =
                match table {
                    Table::ReplicaMeta => ReplicaMeta::read(body, others, registry)
                        .map(|meta| tables.meta = Some(meta)),
                    Table::ConfirmedRow => ConfirmedRow::read(body, others, registry)
                        .map(|row| tables.confirmed.push(row)),
                    Table::SpentId => SpentId::read(body, others, registry)
                        .map(|spent| tables.spent_ids.push(spent)),
                    Table::CursorRec => CursorRec::read(body, others, registry)
                        .map(|cursor| tables.cursors.push(cursor)),
                    Table::KnownScope => KnownScope::read(body, others, registry)
                        .map(|known| tables.known.push(known)),
                    Table::OutboxEntry => OutboxEntry::read(body, others, registry)
                        .map(|entry| tables.outbox.push(entry)),
                    Table::Notice => Notice::read(body, others, registry)
                        .map(|notice| tables.notices.push(notice)),
                    Table::DeviceRow => DeviceRow::read(body, others, registry)
                        .map(|row| tables.device_rows.push(row)),
                    Table::ReversibleAct => ReversibleAct::read(body, others, registry)
                        .map(|act| tables.journal.push(act)),
                    Table::InverseRequest => InverseRequest::read(body, others, registry)
                        .map(|request| tables.inverses.push(request)),
                    Table::CancellationReceipt => CancellationReceipt::read(body, others, registry)
                        .map(|receipt| tables.cancellations.push(receipt)),
                    // The device's one record stands under no replica's handle.
                    Table::DeviceMeta => Err(KeyError::new(table, 0, "a replica's handle").into()),
                };

            // A key its table does not write, or one that names another record than its body, is no store of this build; a body its type does not read is kept as stored, a notice whatever its bytes are.
            let Err(error) = read else {
                continue;
            };
            for body in bodies {
                tables.unread.push(Unread::kept(body, error.clone())?);
            }
        }

        Ok(tables)
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn meta(&self) -> Option<&ReplicaMeta> {
        self.meta.as_ref()
    }

    // The id its meta gives where it stands in a state, whether or not the rest of the meta reads.
    pub fn named_in(&self, state: ReplicaStateName) -> Option<String> {
        let stored = self.meta.as_ref().map(ReplicaMeta::canonical).or_else(|| {
            let mut unread = self.unread.iter();
            unread.find(|kept| kept.table() == Table::ReplicaMeta)?.text()
        })?;
        let meta = Json::parse(stored.as_str().as_bytes()).ok()?;

        let said = |member: &str| meta.get(member).and_then(Json::as_str);
        let replica = said("replica").filter(|_| said("state") == Some(state.name()));
        replica.map(str::to_owned)
    }

    pub fn notices(&self) -> &[Notice] {
        &self.notices
    }

    pub fn unread(&self) -> &[Unread] {
        &self.unread
    }

    // The law's name for the table of each body its type does not read: a staged row's is the one its scope's cursor gives it.
    pub fn unread_tables(&self) -> Vec<&'static str> {
        let named = self.unread.iter().map(|kept| {
            let key = kept.key();
            if kept.table() != Table::ConfirmedRow {
                return kept.table().name();
            }

            let scope = key.parts().get(1);
            let mut cursors = self.cursors.iter();
            let cursor =
                cursors.find(|cursor| scope == Some(&KeyPart::text(&cursor.scope().to_string())));
            cursor.map_or(Table::ConfirmedRow.name(), |cursor| cursor.rows_table(key))
        });
        named.collect()
    }

    // All the replica holds, each as what stores it, table by table; last each body its type does not read, as it came.
    pub(crate) fn entities(&self) -> Vec<&dyn Stored> {
        let mut entities: Vec<&dyn Stored> = Vec::new();
        entities.extend(self.meta.iter().map(|meta| meta as &dyn Stored));
        entities.extend(self.cursors.iter().map(|cursor| cursor as &dyn Stored));
        entities.extend(self.confirmed.iter().map(|row| row as &dyn Stored));
        entities.extend(self.spent_ids.iter().map(|spent| spent as &dyn Stored));
        entities.extend(self.known.iter().map(|known| known as &dyn Stored));
        entities.extend(self.outbox.iter().map(|entry| entry as &dyn Stored));
        entities.extend(self.notices.iter().map(|notice| notice as &dyn Stored));
        entities.extend(self.device_rows.iter().map(|row| row as &dyn Stored));
        entities.extend(self.journal.iter().map(|act| act as &dyn Stored));
        entities.extend(self.inverses.iter().map(|request| request as &dyn Stored));
        entities.extend(self.cancellations.iter().map(|receipt| receipt as &dyn Stored));
        entities.extend(self.unread.iter().map(|kept| kept as &dyn Stored));

        entities
    }

    // One replica of the corpus's device: each table that holds something, as the README orders it.
    pub fn canonical(&self) -> Canonical {
        let mut replica = ObjectWriter::new();
        let handle = &self.handle;

        // One table's records in the order of their keys, which is the corpus's: each in the law's form, or as stored where unread.
        let by_key = |table: Table, read: Vec<(Key, Canonical)>| -> BTreeMap<Key, Canonical> {
            let unread = self.unread.iter().filter(|kept| kept.table() == table);
            let unread = unread.filter_map(|kept| Some((kept.key().clone(), kept.text()?)));
            read.into_iter().chain(unread).collect()
        };
        // A table kept by scope names each scope after the replica's handle.
        let scope_name = |key: &Key| key.parts().get(1).map(KeyPart::name).unwrap_or_default();
        let by_scope = |records: &BTreeMap<Key, Canonical>| {
            let mut scopes: BTreeMap<String, Vec<Canonical>> = BTreeMap::new();
            for (key, record) in records {
                scopes.entry(scope_name(key)).or_default().push(record.clone());
            }
            scopes
        };

        let cancellations = self.cancellations.iter().map(|receipt| {
            let key = CancellationReceipt::key(handle, receipt.inverse_act_id());
            (key, receipt.canonical())
        });
        let cancellations = by_key(Table::CancellationReceipt, cancellations.collect());
        if !cancellations.is_empty() {
            let mut part = replica.array("cancellations");
            cancellations.values().for_each(|receipt| part.canonical(receipt));
        }

        // The row sets a cursor's record names as a boot's staging; a row of any other set is one of its scope's confirmed rows.
        let mut staging: Vec<(String, Vec<KeyPart>, Digest)> = Vec::new();
        for cursor in &self.cursors {
            if let (Some(set), Some(tally)) = (cursor.staging_set(), cursor.staging()) {
                staging.push((cursor.scope().to_string(), set.parts(), tally.digest()));
            }
        }
        staging.sort_by(|(a, ..), (b, ..)| a.cmp(b));
        let is_staged = |key: &Key| staging.iter().any(|(_, set, _)| key.parts().starts_with(set));

        // What is still to be deleted of a set no view reads is no part of the device.
        let rows = self.confirmed.iter().map(|row| {
            let key = ConfirmedRow::key(row.row_set(), row.type_name(), row.id());
            (key, row.canonical())
        });
        let rows = rows.filter(|(key, _)| !self.cursors.iter().any(|cursor| cursor.leaves(key)));
        let rows = by_key(Table::ConfirmedRow, rows.collect());
        let (staged, confirmed): (BTreeMap<Key, Canonical>, BTreeMap<Key, Canonical>) =
            rows.into_iter().partition(|(key, _)| is_staged(key));
        if !confirmed.is_empty() {
            let mut part = replica.object("confirmed");
            for (scope, rows) in &by_scope(&confirmed) {
                let mut list = part.array(scope);
                rows.iter().for_each(|row| list.canonical(row));
            }
        }

        let cursors = self.cursors.iter().map(|cursor| {
            let key = CursorRec::key(handle, cursor.scope());
            (key, cursor.canonical())
        });
        let cursors = by_key(Table::CursorRec, cursors.collect());
        if !cursors.is_empty() {
            let mut part = replica.object("cursors");
            cursors.iter().for_each(|(key, cursor)| part.canonical(&scope_name(key), cursor));
        }

        if !self.device_rows.is_empty() {
            let mut rows: Vec<&DeviceRow> = self.device_rows.iter().collect();
            rows.sort_by(|a, b| {
                let products = Object::compare_keys(a.product(), b.product());
                products.then_with(|| Object::compare_keys(a.row_key(), b.row_key()))
            });
            let mut part = replica.object("device");
            for product in rows.chunk_by(|a, b| a.product() == b.product()) {
                let mut of_product = part.object(product[0].product());
                product
                    .iter()
                    .for_each(|row| of_product.canonical(row.row_key(), &row.canonical()));
            }
        }

        let inverses = self.inverses.iter().map(|request| {
            let key = InverseRequest::key(handle, request.request_id());
            (key, request.canonical())
        });
        let inverses = by_key(Table::InverseRequest, inverses.collect());
        if !inverses.is_empty() {
            let mut part = replica.array("inverses");
            inverses.values().for_each(|request| part.canonical(request));
        }

        let journal = self.journal.iter().map(|act| {
            let key = ReversibleAct::key(handle, act.act_id());
            (key, act.canonical())
        });
        let journal = by_key(Table::ReversibleAct, journal.collect());
        if !journal.is_empty() {
            let mut part = replica.array("journal");
            journal.values().for_each(|act| part.canonical(act));
        }

        let known = self.known.iter().map(|known| {
            let key = KnownScope::key(handle, known.scope());
            (key, known.canonical())
        });
        let known = by_key(Table::KnownScope, known.collect());
        if !known.is_empty() {
            let mut part = replica.object("known");
            known.iter().for_each(|(key, known)| part.canonical(&scope_name(key), known));
        }

        let meta = self.meta.iter().map(|meta| (ReplicaMeta::key(handle), meta.canonical()));
        let meta = by_key(Table::ReplicaMeta, meta.collect());
        meta.values().for_each(|meta| replica.canonical("meta", meta));

        // A notice keeps its position, and an entry its commit order; a body that reads as neither has none, and stands last. A notice whose bytes are no canonical text has no form here, and is left out.
        let mut notices: Vec<&Notice> = self.notices.iter().collect();
        notices.sort_by_key(|notice| notice.position());
        let notices = notices.iter().map(|notice| notice.canonical());
        let unplaced = by_key(Table::Notice, Vec::new());
        let notices: Vec<Canonical> = notices.chain(unplaced.into_values()).collect();
        if !notices.is_empty() {
            let mut part = replica.array("notices");
            notices.iter().for_each(|notice| part.canonical(notice));
        }

        let mut outbox: Vec<&OutboxEntry> = self.outbox.iter().collect();
        outbox.sort_by_key(|entry| entry.commit_order());
        let outbox = outbox.iter().map(|entry| entry.canonical());
        let unplaced = by_key(Table::OutboxEntry, Vec::new());
        let outbox: Vec<Canonical> = outbox.chain(unplaced.into_values()).collect();
        if !outbox.is_empty() {
            let mut part = replica.array("outbox");
            outbox.iter().for_each(|entry| part.canonical(entry));
        }

        let spent = self.spent_ids.iter().map(|spent| {
            let key = SpentId::key(handle, spent.scope(), spent.type_name(), spent.id());
            (key, spent.canonical())
        });
        let spent = by_key(Table::SpentId, spent.collect());
        if !spent.is_empty() {
            let mut part = replica.object("spentIds");
            for (scope, ids) in &by_scope(&spent) {
                let mut list = part.array(scope);
                ids.iter().for_each(|spent| list.canonical(spent));
            }
        }

        if !staging.is_empty() {
            let mut part = replica.object("staging");
            for (scope, set, digest) in &staging {
                let mut staged_set = part.object(scope);
                staged_set.str("digest", &digest.to_string());
                let mut list = staged_set.array("rows");
                let rows = staged.iter().filter(|(key, _)| key.parts().starts_with(set));
                rows.for_each(|(_, row)| list.canonical(row));
            }
        }

        replica.finish()
    }
}
