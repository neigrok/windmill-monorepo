use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use futures_util::TryStreamExt;
use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Row};
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::digest::RowHash;
use sync_core::id::{AccountId, RecordId, RecordKey, ScopeKey, ScopePlace, TreeId, TypeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::{ByteCount, OWNED_SLICE_SCOPES, TOOL_SLICE_BYTES, TOOL_SLICE_ROWS};
use sync_core::row::Row as SyncRow;
use sync_core::seq::{Seq, Serial};
use sync_server::errors::{FaultCause, StoreFault};
use sync_server::ports::store::{
    Batch, Feed, FeedMark, FeedPage, FeedPageBuilder, FoundRows, OwnedRows, OwnerWideRef,
    RowAddress, RowRepository, RowState, RowWrite, SerialGroup, StoredRow, Tally,
};

use crate::columns::Column;
use crate::errors::{lock_fault, store_fault};
use crate::scopes::ScopeColumns;

// Every scope's rows, present, dead and spent, in `sync.rows`, each scope's in its feed order.
pub struct PgRows<'t> {
    connection: &'t mut PgConnection,
    registry: &'t Registry,
}

impl<'t> PgRows<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection, registry: &'t Registry) -> Self {
        Self {
            connection,
            registry,
        }
    }

    // The feed's rows after the mark through `through`, as stored until the page stops; a boot reads `rows_boot` alone.
    pub async fn read_page(
        &mut self,
        scope: &ScopeKey,
        after: Option<&FeedMark>,
        through: Option<Seq>,
        feed: Feed,
        budget: ByteCount,
    ) -> Result<FeedPage, StoreFault> {
        let after_key = after.and_then(FeedMark::key);
        let after_type = after_key.map(|key| self.registry.type_decl_by_id(key.type_id()).name());
        let after_id = after_key.map(|key| key.id().canonical().as_str().as_bytes());
        let boot_feed = match feed {
            Feed::Live => false,
            Feed::Boot => true,
        };

        let rows = sqlx::query(
            "select $1 as scope, seq, type, id, wire, hash
             from sync.read_feed($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(scope.as_str())
        .bind(after.map(|mark| mark.seq().get().cast_signed()))
        .bind(after_type)
        .bind(after_id)
        .bind(through.map(|seq| seq.get().cast_signed()))
        .bind(boot_feed)
        .bind(i64::try_from(budget.get()).unwrap_or(i64::MAX))
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let mut page = FeedPageBuilder::new(budget);
        let mut last = None;
        for row in &rows {
            let seq: i64 = row.try_get("seq").map_err(store_fault)?;

            let seq = Column::new("sync.rows.seq").seq(seq)?;
            let (wire, _) = RowColumns::decode_wire(self.registry, row)?;
            if !page.offer(seq, wire.as_str()) {
                break;
            }
            last = Some(row);
        }

        let last_key = last.map(|row| RowColumns::decode_key(self.registry, row)).transpose()?;
        Ok(page.finish(last_key))
    }

    // The scope's rows a boot through `through` keeps, counted in `rows_boot` alone.
    pub async fn count_boot(&mut self, scope: &ScopeKey, through: Seq) -> Result<u64, StoreFault> {
        let counted: i64 = sqlx::query_scalar(
            "select count(*)
             from sync.rows r
             where r.scope_id = (select s.id from sync.scopes s where s.key = $1)
               and r.boot and r.seq <= $2",
        )
        .bind(scope.as_str())
        .bind(through.get().cast_signed())
        .fetch_one(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        Ok(Column::new("count(sync.rows)").count(counted)?)
    }

    // One ordered probe of `rows_visible` per type, which a planner costing `exists` might scan past.
    pub async fn holds_visible(
        &mut self,
        scope: &ScopeKey,
        types: &[TypeId],
    ) -> Result<bool, StoreFault> {
        let types: Vec<&str> =
            types.iter().map(|type_id| self.registry.type_decl_by_id(*type_id).name()).collect();

        sqlx::query_scalar(
            "select exists (
               select from unnest($2::text[]) as k(type)
               cross join lateral (
                 select from sync.rows r
                 where r.scope_id = (select s.id from sync.scopes s where s.key = $1)
                   and r.type = k.type and r.visible
                 order by r.ru desc
                 limit 1
               ) as held
             )",
        )
        .bind(scope.as_str())
        .bind(types)
        .fetch_one(&mut *self.connection)
        .await
        .map_err(store_fault)
    }

    // Counts the type's visible rows in `rows_visible`, and finds the greatest ru by one backward probe of it.
    pub async fn tally_visible(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> Result<Tally, StoreFault> {
        let tallied = sqlx::query(
            "select
               (select count(*) from sync.rows r
                where r.scope_id = (select s.id from sync.scopes s where s.key = $1)
                  and r.type = $2 and r.visible) as count,
               (select r.ru from sync.rows r
                where r.scope_id = (select s.id from sync.scopes s where s.key = $1)
                  and r.type = $2 and r.visible
                order by r.ru desc
                limit 1) as last_written_at",
        )
        .bind(scope.as_str())
        .bind(self.registry.type_decl_by_id(type_id).name())
        .fetch_one(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let count: i64 = tallied.try_get("count").map_err(store_fault)?;
        let last_written_at: Option<i64> =
            tallied.try_get("last_written_at").map_err(store_fault)?;

        let count = Column::new("count(sync.rows)").count(count)?;
        let last_written_at = last_written_at.map(|ru| Column::new("sync.rows.ru").epoch_ms(ru));
        Ok(Tally::new(count, last_written_at.transpose()?))
    }

    // The type's present and dead rows of the scope, decoded, in id order.
    pub async fn find_rows(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> Result<Vec<SyncRow>, StoreFault> {
        let rows = sqlx::query(
            "select $1 as scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from sync.rows r
             where r.scope_id = (select s.id from sync.scopes s where s.key = $1)
               and r.type = $2 and r.state <> 'spent'
             order by r.id",
        )
        .bind(scope.as_str())
        .bind(self.registry.type_decl_by_id(type_id).name())
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let mut decoded = Vec::new();
        for row in &rows {
            let stored = RowColumns::decode(self.registry, row)?;
            decoded.extend(stored.row()?);
        }

        Ok(decoded)
    }

    // One ordered probe of the key per id, which a planner costing `any` for scopes of a common size might scan past.
    pub async fn find_rows_by_ids(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
        ids: &[RecordId],
    ) -> Result<Vec<SyncRow>, StoreFault> {
        let wanted: BTreeSet<&[u8]> =
            ids.iter().map(|id| id.canonical().as_str().as_bytes()).collect();
        let wanted: Vec<&[u8]> = wanted.into_iter().collect();

        let rows = sqlx::query(
            "select $1 as scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from unnest($3::bytea[]) as k(id)
             cross join lateral (
               select * from sync.rows r
               where r.scope_id = (select s.id from sync.scopes s where s.key = $1)
                 and r.type = $2 and r.id between k.id and k.id
               order by r.id
               limit 1
             ) as r
             where r.state <> 'spent'
             order by r.id",
        )
        .bind(scope.as_str())
        .bind(self.registry.type_decl_by_id(type_id).name())
        .bind(wanted)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let mut decoded = Vec::new();
        for row in &rows {
            let stored = RowColumns::decode(self.registry, row)?;
            decoded.extend(stored.row()?);
        }

        Ok(decoded)
    }

    // Slice by slice of scopes, each probed by id alone, its rows of each asked type of its kind in id order.
    pub async fn find_in_scopes(
        &mut self,
        scope_ids: &[i64],
        types: &[TypeId],
    ) -> Result<OwnedRows, StoreFault> {
        let wanted: BTreeSet<TypeId> = types.iter().copied().collect();
        let mut type_names = Vec::new();
        let mut scope_kinds = Vec::new();
        for type_id in wanted {
            let type_decl = self.registry.type_decl_by_id(type_id);
            type_names.push(type_decl.name());
            scope_kinds.push(type_decl.scope().kind_name());
        }

        let mut owned = OwnedRows::new();
        for slice in scope_ids.chunks(OWNED_SLICE_SCOPES) {
            let mut lines = sqlx::query(
                "select o.key as scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                        r.hash, r.body_hash, r.rc, r.ru
                 from unnest($1::bigint[]) as i(id)
                 cross join lateral (select * from sync.scopes s where s.id = i.id offset 0) as o
                 join unnest($2::text[], $3::sync.scope_kind[]) as k(type, kind) on k.kind = o.kind
                 cross join lateral (
                   select * from sync.rows r
                   where r.scope_id = o.id and r.type = k.type and r.state <> 'spent'
                   order by r.id
                 ) as r",
            )
            .bind(slice)
            .bind(type_names.as_slice())
            .bind(scope_kinds.as_slice())
            .fetch(&mut *self.connection);

            while let Some(line) = lines.try_next().await.map_err(store_fault)? {
                let stored = RowColumns::decode(self.registry, &line)?;
                owned.add(&stored)?;
            }
        }

        Ok(owned)
    }

    // Each owner-wide entry probed alone, then each overlay found and its tree by key: no plan walks his scopes.
    pub async fn find_owned_by_ref(
        &mut self,
        owner: &AccountId,
        owner_wide: &OwnerWideRef<'_>,
        ids: &[RecordId],
    ) -> Result<BTreeMap<RowAddress, SyncRow>, StoreFault> {
        let type_decl = owner_wide.type_decl();
        let field = owner_wide.field();
        let wanted: BTreeSet<&RecordId> = ids.iter().collect();
        let owned_entries: Vec<Canonical> = wanted
            .into_iter()
            .map(|named| RefColumns::owned_entry(owner, type_decl, field, named))
            .collect();
        let entries: Vec<&[u8]> =
            owned_entries.iter().map(|entry| entry.as_str().as_bytes()).collect();

        let lines = sqlx::query(
            "with found as materialized (
               select r.* from unnest($2::bytea[]) as e(entry)
               cross join lateral (select * from sync.rows r where r.refs && array[e.entry] offset 0) as r
             ),
             overlays as materialized (
               select o.id, o.key from (select distinct f.scope_id from found f) as f
               cross join lateral (select * from sync.scopes s where s.id = f.scope_id offset 0) as o
               where o.state = 'alive'
                 and (select t.owner from sync.scopes t where t.key = 'tree:' || o.tree) = $1
             )
             select o.key as scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from found r
             join overlays o on o.id = r.scope_id",
        )
        .bind(owner.as_str())
        .bind(entries)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let mut found = BTreeMap::new();
        for line in &lines {
            let stored = RowColumns::decode(self.registry, line)?;
            if let Some(row) = stored.row()? {
                found.insert(stored.address().clone(), row);
            }
        }

        Ok(found)
    }

    // Every row, by scope, type and id, as a server state writes them: each decoded for its peers.
    pub async fn find_all(&mut self) -> Result<Vec<RowWrite>, StoreFault> {
        let rows = sqlx::query(
            "select s.key as scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from sync.rows r
             join sync.scopes s on s.id = r.scope_id
             order by s.key, r.type, r.id",
        )
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let mut writes = Vec::new();
        for row in &rows {
            let stored = RowColumns::decode(self.registry, row)?;
            writes.push(RowWrite::decoded(stored)?);
        }

        Ok(writes)
    }

    // Each row over its stored one with its serials and refs, each row's refs a slice of one entries array.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        if batch.rows().is_empty() {
            return Ok(());
        }

        let mut columns = RowColumns::new();
        let mut serials = SerialColumns::new();
        let mut refs = RefColumns::new(self.registry);
        for write in batch.rows().values() {
            columns.push(write);
            serials.push(write);
            refs.push(write)?;
        }

        let write = sqlx::query(
            "with written as (
               select * from unnest($1::text[], $2::text[], $3::bytea[], $4::bigint[], $5::text[],
                                    $6::bytea[], $7::bytea[], $8::bytea[], $9::bytea[],
                                    $10::bigint[], $11::bigint[], $12::boolean[], $13::boolean[],
                                    $14::bytea[], $22::integer[], $23::integer[])
                 as w(scope, type, id, seq, state, wire, hash, body, body_hash, rc, ru, boot,
                      visible, parent, refs_first, refs_last)
             ),
             numbered as (
               select * from unnest($15::text[], $16::text[], $17::bytea[], $18::text[],
                                    $19::bytea[], $20::bigint[])
                 as n(scope, type, id, field, next, serial)
             ),
             unnumbered as (
               delete from sync.row_serials v
               using written w
               where v.scope_id = (select s.id from sync.scopes s where s.key = w.scope)
                 and v.type = w.type and v.id = w.id
                 and not exists (
                   select from numbered n
                   where n.scope = w.scope and n.type = w.type and n.id = w.id
                     and n.field = v.field
                 )
             ),
             renumbered as (
               insert into sync.row_serials (scope_id, type, id, field, grp, serial)
               select (select s.id from sync.scopes s where s.key = n.scope), n.type, n.id,
                      n.field, sha256(n.next), n.serial
               from numbered n
               on conflict (scope_id, type, id, field) do update set
                 grp = excluded.grp, serial = excluded.serial
             )
             insert into sync.rows (scope_id, type, id, seq, state, wire, hash, body, body_hash, rc,
                                    ru, boot, visible, parent, refs)
             select (select s.id from sync.scopes s where s.key = w.scope), w.type, w.id, w.seq,
                    w.state::sync.row_state, w.wire, w.hash, w.body, w.body_hash, w.rc, w.ru, w.boot,
                    w.visible, w.parent, ($21::bytea[])[w.refs_first:w.refs_last]
             from written w
             on conflict (scope_id, type, id) do update set
               seq = excluded.seq, state = excluded.state, wire = excluded.wire,
               hash = excluded.hash, body = excluded.body, body_hash = excluded.body_hash,
               rc = excluded.rc, ru = excluded.ru, boot = excluded.boot,
               visible = excluded.visible, parent = excluded.parent, refs = excluded.refs",
        );
        let write = columns.bind(write);
        let write = serials.bind(write);
        refs.bind(write).execute(&mut *self.connection).await.map_err(store_fault)?;

        Ok(())
    }

    // One ordered probe of `rows_global` per type, so a planner never scans the table for a type it does not hold.
    pub async fn find_held_types(
        &mut self,
        type_names: &[&str],
    ) -> Result<BTreeSet<String>, StoreFault> {
        let held: Vec<String> = sqlx::query_scalar(
            "select k.type from unnest($1::text[]) as k(type)
             cross join lateral (
               select from sync.rows r where r.type = k.type order by r.type, r.id limit 1
             ) as held",
        )
        .bind(type_names)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        Ok(held.into_iter().collect())
    }

    // The next rows after the mark in key order, within `TOOL_SLICE_ROWS` and `TOOL_SLICE_BYTES`, of every type alike.
    pub async fn read_slice(
        &mut self,
        after: &RowMark,
        through_scope: i64,
    ) -> Result<Vec<SlicedRow<'t>>, StoreFault> {
        // The last scope bounds after the limit: as a walk condition, an unanalyzed planner may sort every later row.
        let rows = sqlx::query(
            "select (select s.key from sync.scopes s where s.id = w.scope_id) as scope, w.* from (
               select n.*, sum(n.bytes) over (order by n.scope_id, n.type, n.id) as through_bytes
               from (
                 select r.scope_id, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                        r.hash, r.body_hash, r.rc, r.ru, r.boot, r.visible, r.parent, r.refs,
                        octet_length(r.wire) + coalesce(octet_length(r.body), 0) as bytes
                 from sync.rows r
                 where (r.scope_id, r.type, r.id) > ($1, $2, $3)
                 order by r.scope_id, r.type, r.id
                 limit $5
               ) as n
             ) as w
             where w.scope_id <= $4 and w.through_bytes - w.bytes < $6
             order by w.scope_id, w.type, w.id",
        )
        .bind(after.scope_id())
        .bind(after.type_name())
        .bind(after.id())
        .bind(through_scope)
        .bind(i64::try_from(TOOL_SLICE_ROWS).unwrap_or(i64::MAX))
        .bind(i64::try_from(TOOL_SLICE_BYTES.get()).unwrap_or(i64::MAX))
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.into_iter().map(|row| SlicedRow::new(self.registry, row)).collect()
    }

    // The flags of these rows set as given, and how many rows that was.
    pub async fn put_visible(&mut self, flags: &[(RowMark, bool)]) -> Result<u64, StoreFault> {
        let scope_ids: Vec<i64> = flags.iter().map(|(mark, _)| mark.scope_id()).collect();
        let types: Vec<&str> = flags.iter().map(|(mark, _)| mark.type_name()).collect();
        let ids: Vec<&[u8]> = flags.iter().map(|(mark, _)| mark.id()).collect();
        let visibles: Vec<bool> = flags.iter().map(|(_, visible)| *visible).collect();

        let changed = sqlx::query(
            "update sync.rows r set visible = w.visible
             from unnest($1::bigint[], $2::text[], $3::bytea[], $4::boolean[])
                  as w(scope_id, type, id, visible)
             where r.scope_id = w.scope_id and r.type = w.type and r.id = w.id",
        )
        .bind(scope_ids)
        .bind(types)
        .bind(ids)
        .bind(visibles)
        .execute(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        Ok(changed.rows_affected())
    }

    // Every row these scopes store, dead ones and spent ids with them, counted before they are purged.
    pub async fn count(&mut self, scope_ids: &[i64]) -> Result<u64, StoreFault> {
        let counted: i64 =
            sqlx::query_scalar("select count(*) from sync.rows where scope_id = any($1::bigint[])")
                .bind(scope_ids)
                .persistent(false)
                .fetch_one(&mut *self.connection)
                .await
                .map_err(store_fault)?;

        Ok(Column::new("count(sync.rows)").count(counted)?)
    }

    // The serials first: each names the row it numbers.
    pub async fn purge(&mut self, scope_ids: &[i64]) -> Result<(), StoreFault> {
        let deletes = [
            "delete from sync.row_serials where scope_id = any($1::bigint[])",
            "delete from sync.rows where scope_id = any($1::bigint[])",
        ];
        for delete in deletes {
            sqlx::query(delete)
                .bind(scope_ids)
                .persistent(false)
                .execute(&mut *self.connection)
                .await
                .map_err(store_fault)?;
        }

        Ok(())
    }
}

impl RowRepository for PgRows<'_> {
    // One ordered probe of the key per row, where `rows_global` would read every scope's row of its type and id.
    async fn find(&mut self, rows: &[RowAddress]) -> Result<FoundRows, StoreFault> {
        let found = FoundColumns::new(rows.iter().map(RowAddress::scope).collect());

        let find = FoundColumns::select(
            "select k.scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from unnest($2::text[], $3::text[], $4::bytea[]) as k(scope, type, id)
             cross join lateral (
               select * from sync.rows r
               where r.scope_id = (select s.id from sync.scopes s where s.key = k.scope)
                 and r.type = k.type and r.id between k.id and k.id
               order by r.id
               limit 1
             ) as r",
        );
        let lines = AddressColumns::new(self.registry, rows)
            .bind(found.bind(sqlx::query(AssertSqlSafe(find))))
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        found.decode(self.registry, &lines)
    }

    // Each row once, found as `find` finds it and locked as it is found: in scope, type and id byte order.
    async fn lock(&mut self, rows: &[RowAddress]) -> Result<Vec<StoredRow>, StoreFault> {
        let lock = sqlx::query(
            "select k.scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from (
               select * from unnest($1::text[], $2::text[], $3::bytea[]) as k(scope, type, id)
               order by k.scope collate \"C\", k.type collate \"C\", k.id
             ) as k
             cross join lateral (
               select * from sync.rows r
               where r.scope_id = (select s.id from sync.scopes s where s.key = k.scope)
                 and r.type = k.type and r.id between k.id and k.id
               order by r.id
               limit 1
               for no key update
             ) as r",
        );
        let locked = AddressColumns::new(self.registry, rows)
            .bind(lock)
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        locked.iter().map(|row| RowColumns::decode(self.registry, row)).collect()
    }

    // Each id's lock in the lock keys' order, so overlapping writers queue, never deadlock.
    async fn lock_ids(&mut self, keys: &[RecordKey]) -> Result<(), StoreFault> {
        let types: Vec<&str> =
            keys.iter().map(|key| self.registry.type_decl_by_id(key.type_id()).name()).collect();
        let ids: Vec<&str> = keys.iter().map(|key| key.id().canonical().as_str()).collect();

        sqlx::query(
            "select pg_advisory_xact_lock(lock_key)
             from unnest(array(
               select distinct hashtextextended('id ' || k.type || ' ' || k.id, 0)
               from unnest($1::text[], $2::text[]) as k(type, id)
               order by 1
             )) as lock_key",
        )
        .bind(types)
        .bind(ids)
        .execute(&mut *self.connection)
        .await
        .map_err(lock_fault)?;

        Ok(())
    }

    // Each key once, in key order, then its holders in scope order.
    async fn find_holders(&mut self, keys: &[RecordKey]) -> Result<Vec<RowAddress>, StoreFault> {
        let wanted: BTreeSet<&RecordKey> = keys.iter().collect();
        let types: Vec<&str> =
            wanted.iter().map(|key| self.registry.type_decl_by_id(key.type_id()).name()).collect();
        let ids: Vec<&[u8]> =
            wanted.iter().map(|key| key.id().canonical().as_str().as_bytes()).collect();

        let holders = sqlx::query(
            "select (select s.key from sync.scopes s where s.id = r.scope_id) as scope, r.type, r.id
             from unnest($1::text[], $2::bytea[]) with ordinality as k(type, id, at)
             join sync.rows r on r.type = k.type and r.id = k.id
             order by k.at, scope",
        )
        .bind(types)
        .bind(ids)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let mut addresses = Vec::new();
        for holder in &holders {
            let scope: String = holder.try_get("scope").map_err(store_fault)?;

            let scope = Column::new("sync.scopes.key").scope_key(&scope)?;
            let key = RowColumns::decode_key(self.registry, holder)?;
            addresses.push(RowAddress::new(scope, key));
        }

        Ok(addresses)
    }

    // Each group once, its greatest entry one index probe away; a group with none is left out.
    async fn find_max_serials(
        &mut self,
        groups: &[SerialGroup],
    ) -> Result<BTreeMap<SerialGroup, Serial>, StoreFault> {
        let wanted: BTreeSet<&SerialGroup> = groups.iter().collect();

        let mut scopes = Vec::new();
        let mut types = Vec::new();
        let mut fields = Vec::new();
        let mut nexts = Vec::new();
        for group in &wanted {
            let type_decl = self.registry.type_decl_by_id(group.type_id());
            let Some(field) = type_decl.field_by_id(group.field()) else {
                unreachable!("a serial group's field is a field of its type");
            };

            scopes.push(group.scope().as_str());
            types.push(type_decl.name());
            fields.push(field.name());
            nexts.push(group.next().as_str().as_bytes());
        }

        let found = sqlx::query(
            "select g.place, peer.serial
             from unnest($1::text[], $2::text[], $3::text[], $4::bytea[])
                  with ordinality as g(scope, type, field, next, place)
             cross join lateral (
               select v.serial from sync.row_serials v
               where v.scope_id = (select s.id from sync.scopes s where s.key = g.scope)
                 and v.type = g.type and v.field = g.field and v.grp = sha256(g.next)
               order by v.serial desc
               limit 1
             ) as peer",
        )
        .bind(scopes)
        .bind(types)
        .bind(fields)
        .bind(nexts)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let mut places: BTreeMap<i64, &SerialGroup> = (1..).zip(wanted).collect();
        let mut greatest = BTreeMap::new();
        for row in &found {
            let place: i64 = row.try_get("place").map_err(store_fault)?;
            let serial: i64 = row.try_get("serial").map_err(store_fault)?;

            let Some(group) = places.remove(&place) else {
                unreachable!("a serial is found once, at the place of a group asked for");
            };
            let serial = Column::new("sync.row_serials.serial").serial(serial)?;
            greatest.insert(group.clone(), serial);
        }

        Ok(greatest)
    }

    // A parent of a type the child type's parent field does not name has none.
    async fn find_children(
        &mut self,
        parents: &[RowAddress],
        child_type: TypeId,
    ) -> Result<FoundRows, StoreFault> {
        let child_decl = self.registry.type_decl_by_id(child_type);
        let parent_type = child_decl.parent().and_then(FieldDecl::target);
        let wanted: BTreeSet<&RowAddress> =
            parents.iter().filter(|parent| Some(parent.key().type_id()) == parent_type).collect();
        let scopes: Vec<&str> = wanted.iter().map(|parent| parent.scope().as_str()).collect();
        let ids: Vec<&[u8]> =
            wanted.iter().map(|parent| parent.key().id().canonical().as_str().as_bytes()).collect();

        let found = FoundColumns::new(parents.iter().map(RowAddress::scope).collect());
        let find = FoundColumns::select(
            "select k.scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from unnest($2::text[], $3::bytea[]) as k(scope, parent)
             join sync.rows r
               on r.scope_id = (select s.id from sync.scopes s where s.key = k.scope)
                  and r.type = $4 and r.parent = k.parent",
        );
        let lines = found
            .bind(sqlx::query(AssertSqlSafe(find)))
            .bind(scopes)
            .bind(ids)
            .bind(child_decl.name())
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        found.decode(self.registry, &lines)
    }

    // Through `rows_refs` alone: its entries name the scope and the type, so the read asks for nothing else.
    async fn find_by_ref(
        &mut self,
        scope: &ScopeKey,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> Result<FoundRows, StoreFault> {
        let type_decl = self.registry.type_decl_by_id(field.owner());
        let wanted: BTreeSet<&RecordId> = ids.iter().collect();
        let entries: Vec<Canonical> = wanted
            .into_iter()
            .map(|named| RefColumns::entry(scope, type_decl, field, named))
            .collect();
        let entries: Vec<&[u8]> = entries.iter().map(|entry| entry.as_str().as_bytes()).collect();

        let found = FoundColumns::new(BTreeSet::from([scope]));
        let find = FoundColumns::select(
            "select $2 as scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from sync.rows r
             where r.refs && $3::bytea[]",
        );
        let lines = found
            .bind(sqlx::query(AssertSqlSafe(find)))
            .bind(scope.as_str())
            .bind(entries)
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        found.decode(self.registry, &lines)
    }

    // Through `rows_alive`, which holds no dead or spent row.
    async fn find_alive(&mut self, scope: &ScopeKey) -> Result<FoundRows, StoreFault> {
        let found = FoundColumns::new(BTreeSet::from([scope]));

        let find = FoundColumns::select(
            "select $2 as scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from sync.rows r
             where r.scope_id = (select s.id from sync.scopes s where s.key = $2)
               and r.state = 'present'",
        );
        let lines = found
            .bind(sqlx::query(AssertSqlSafe(find)))
            .bind(scope.as_str())
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        found.decode(self.registry, &lines)
    }

    // A range of the primary key.
    async fn find_by_type(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> Result<FoundRows, StoreFault> {
        let found = FoundColumns::new(BTreeSet::from([scope]));

        let find = FoundColumns::select(
            "select $2 as scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from sync.rows r
             where r.scope_id = (select s.id from sync.scopes s where s.key = $2)
               and r.type = $3",
        );
        let lines = found
            .bind(sqlx::query(AssertSqlSafe(find)))
            .bind(scope.as_str())
            .bind(self.registry.type_decl_by_id(type_id).name())
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        found.decode(self.registry, &lines)
    }

    // Overlays are one `scopes_owned` range and each overlay's rows a key range `offset 0` keeps whole.
    async fn find_in_overlays(
        &mut self,
        owner: &AccountId,
        type_id: TypeId,
    ) -> Result<FoundRows, StoreFault> {
        let found = FoundColumns::new(BTreeSet::new());

        let find = FoundColumns::select_beside(
            "overlays",
            "select o.key as scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                    r.hash, r.body_hash, r.rc, r.ru
             from overlays o
             cross join lateral (
               select * from sync.rows r where r.scope_id = o.id and r.type = $2 offset 0
             ) as r",
        );
        let find = format!(
            "with overlays as (
               select o.* from sync.scopes o
               where o.owner = $1
                 and o.key >= 'acct:' || $1 || '/overlay/' and o.key < 'acct:' || $1 || '/overlay0'
                 and o.kind = 'overlay' and o.state = 'alive'
                 and (select t.owner from sync.scopes t where t.key = 'tree:' || o.tree) = $1
             )
             {find}"
        );
        let lines = sqlx::query(AssertSqlSafe(find))
            .bind(owner.as_str())
            .bind(self.registry.type_decl_by_id(type_id).name())
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        found.decode(self.registry, &lines)
    }

    // Each overlay and its tree a probe of a key, then `rows_refs` for its own entries; heads where rows stand.
    async fn find_by_ref_in_overlays(
        &mut self,
        owner: &AccountId,
        trees: &[TreeId],
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> Result<FoundRows, StoreFault> {
        let type_decl = self.registry.type_decl_by_id(field.owner());
        let named_trees: BTreeSet<&TreeId> = trees.iter().collect();
        let overlays: Vec<ScopeKey> = named_trees
            .into_iter()
            .map(|tree| {
                let account = owner.clone();
                let tree = tree.clone();
                ScopeKey::named(&ScopePlace::Overlay { account, tree })
            })
            .collect();

        let wanted: BTreeSet<&RecordId> = ids.iter().collect();
        let mut entries: Vec<Canonical> = Vec::new();
        for overlay in &overlays {
            entries.extend(
                wanted.iter().map(|named| RefColumns::entry(overlay, type_decl, field, named)),
            );
        }
        let entries: Vec<&[u8]> = entries.iter().map(|entry| entry.as_str().as_bytes()).collect();
        let keys: Vec<&str> = overlays.iter().map(ScopeKey::as_str).collect();
        let Ok(each) = i32::try_from(wanted.len()) else {
            unreachable!("a read names fewer ids than an array's subscripts reach");
        };

        let found = FoundColumns::new(BTreeSet::new());
        let find = FoundColumns::select_beside(
            "overlays o where o.key in (select f.scope from found f)",
            "select * from found",
        );
        let find = format!(
            "with overlays as (
               select o.*, k.place from unnest($2::text[]) with ordinality as k(key, place)
               cross join lateral (select * from sync.scopes s where s.key = k.key offset 0) as o
               where o.state = 'alive'
                 and (select t.owner from sync.scopes t where t.key = 'tree:' || o.tree) = $1
             ),
             found as (
               select o.key as scope, r.type, r.id, r.seq, r.state::text as state, r.wire, r.body,
                      r.hash, r.body_hash, r.rc, r.ru
               from overlays o
               cross join lateral (
                 select * from sync.rows r
                 where r.refs && ($3::bytea[])[(o.place - 1) * $4 + 1 : o.place * $4] offset 0
               ) as r
             )
             {find}"
        );
        let lines = sqlx::query(AssertSqlSafe(find))
            .bind(owner.as_str())
            .bind(keys)
            .bind(entries)
            .bind(each)
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        found.decode(self.registry, &lines)
    }
}

// Rows and the heads of their asked scopes in one statement, of one moment; each head a line of its own.
pub struct FoundColumns<'r> {
    asked: BTreeSet<&'r ScopeKey>,
}

impl<'r> FoundColumns<'r> {
    pub fn new(asked: BTreeSet<&'r ScopeKey>) -> Self {
        Self { asked }
    }

    // Its first parameter is the scopes asked; `rows` selects the rows, with its own parameters from the second on.
    pub fn select(rows: &str) -> String {
        Self::select_beside("sync.scopes where key = any($1::text[])", rows)
    }

    // The heads `heads` names, of `sync.scopes` or of a relation of its columns, beside the rows `rows` selects.
    pub fn select_beside(heads: &str, rows: &str) -> String {
        format!(
            "select key, kind::text as kind, owner, governor_scope, governor_type, seq,
                    state::text as state, counters::text as counters,
                    encode(digest, 'hex') as digest, open, clock_ms, dead_at, null as scope,
                    null as type, null as id, null as wire, null as body, null as hash,
                    null as body_hash, null as rc, null as ru
             from {heads}
             union all
             select null, null, null, null, null, found.seq, found.state, null, null, null, null, null,
                    found.scope, found.type, found.id, found.wire, found.body, found.hash,
                    found.body_hash, found.rc, found.ru
             from ({rows}) as found"
        )
    }

    pub fn bind<'q>(
        &self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        let asked: Vec<&str> = self.asked.iter().map(|scope| scope.as_str()).collect();
        query.bind(asked)
    }

    // A line with a scope's key is a head, and any other a row.
    pub fn decode(self, registry: &Registry, lines: &[PgRow]) -> Result<FoundRows, StoreFault> {
        let mut heads = Vec::new();
        let mut rows = Vec::new();
        for line in lines {
            let key: Option<&str> = line.try_get("key").map_err(store_fault)?;
            match key {
                Some(_) => heads.push(ScopeColumns::decode(registry, line)?),
                None => rows.push(RowColumns::decode(registry, line)?),
            }
        }
        Ok(FoundRows::new(&self.asked, heads, rows))
    }
}

// A row's place in the primary key's order, which a tool walks the store by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowMark {
    scope_id: i64,
    type_name: String,
    id: Vec<u8>,
}

impl RowMark {
    pub fn new(scope_id: i64, type_name: &str, id: &[u8]) -> Self {
        Self {
            scope_id,
            type_name: type_name.into(),
            id: id.into(),
        }
    }

    pub fn scope_id(&self) -> i64 {
        self.scope_id
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    // The id's JCS as stored, whatever it holds by now.
    pub fn id(&self) -> &[u8] {
        &self.id
    }
}

// A row a tool reads, decoded when it asks, so that one damaged row stops no walk of the others.
pub struct SlicedRow<'r> {
    registry: &'r Registry,
    columns: PgRow,
    scope: String,
    mark: RowMark,
    kept_hash: Option<RowHash>,
    boot: bool,
    visible: bool,
    parent: Option<Vec<u8>>,
    refs: Option<Vec<Vec<u8>>>,
}

impl<'r> SlicedRow<'r> {
    pub fn new(registry: &'r Registry, columns: PgRow) -> Result<Self, StoreFault> {
        let scope_id: i64 = columns.try_get("scope_id").map_err(store_fault)?;
        let type_name: String = columns.try_get("type").map_err(store_fault)?;
        let id: Vec<u8> = columns.try_get("id").map_err(store_fault)?;
        let state: String = columns.try_get("state").map_err(store_fault)?;
        let hash: Vec<u8> = columns.try_get("hash").map_err(store_fault)?;

        let hash = Column::new("sync.rows.hash").row_hash(&hash)?;
        Ok(Self {
            registry,
            scope: columns.try_get("scope").map_err(store_fault)?,
            mark: RowMark::new(scope_id, &type_name, &id),
            kept_hash: (state == "present").then_some(hash),
            boot: columns.try_get("boot").map_err(store_fault)?,
            visible: columns.try_get("visible").map_err(store_fault)?,
            parent: columns.try_get("parent").map_err(store_fault)?,
            refs: columns.try_get("refs").map_err(store_fault)?,
            columns,
        })
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    pub fn mark(&self) -> &RowMark {
        &self.mark
    }

    // What the row adds to its scope's digest by the hash kept for it, whether or not its text still is it.
    pub fn kept_hash(&self) -> Option<RowHash> {
        self.kept_hash
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    pub fn stored(&self) -> Result<StoredRow, StoreFault> {
        RowColumns::decode(self.registry, &self.columns)
    }

    // The first column beside the row's own that this write of it would leave otherwise.
    pub fn find_other_column(
        &self,
        written: &RowWrite,
    ) -> Result<Option<&'static str>, StoreFault> {
        if self.boot != Feed::Boot.keeps(written.stored_row()) {
            return Ok(Some("boot"));
        }
        if self.visible != written.visible() {
            return Ok(Some("visible"));
        }

        let parent = written.parent().map(|parent| parent.canonical().as_str().as_bytes());
        if self.parent.as_deref() != parent {
            return Ok(Some("parent"));
        }

        let refs = RefColumns::entries(self.registry, written)?;
        let refs = refs.iter().map(|entry| entry.as_str().as_bytes());
        let stored = self.refs.iter().flatten().map(Vec::as_slice);
        Ok((!stored.eq(refs)).then_some("refs"))
    }
}

// The rows a statement names, each once, as the arrays of its `unnest`.
pub struct AddressColumns<'r> {
    scopes: Vec<&'r str>,
    types: Vec<&'r str>,
    ids: Vec<&'r [u8]>,
}

impl<'r> AddressColumns<'r> {
    pub fn new(registry: &'r Registry, rows: &'r [RowAddress]) -> Self {
        let mut columns = Self {
            scopes: Vec::new(),
            types: Vec::new(),
            ids: Vec::new(),
        };

        let wanted: BTreeSet<&RowAddress> = rows.iter().collect();
        for row in wanted {
            columns.scopes.push(row.scope().as_str());
            columns.types.push(registry.type_decl_by_id(row.key().type_id()).name());
            columns.ids.push(row.key().id().canonical().as_str().as_bytes());
        }
        columns
    }

    // The three arrays, after what the query already binds.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query.bind(self.scopes).bind(self.types).bind(self.ids)
    }
}

// Row writes as `sync.rows`' columns, one array each for an `unnest`, and stored rows read back.
#[derive(Default)]
pub struct RowColumns<'r> {
    scopes: Vec<&'r str>,
    types: Vec<&'r str>,
    ids: Vec<&'r [u8]>,
    seqs: Vec<i64>,
    states: Vec<&'static str>,
    wires: Vec<&'r [u8]>,
    hashes: Vec<[u8; 32]>,
    bodies: Vec<Option<&'r [u8]>>,
    body_hashes: Vec<Option<[u8; 32]>>,
    created: Vec<Option<i64>>,
    updated: Vec<Option<i64>>,
    boots: Vec<bool>,
    visibles: Vec<bool>,
    parents: Vec<Option<&'r [u8]>>,
}

impl<'r> RowColumns<'r> {
    pub fn new() -> Self {
        Self::default()
    }

    // A row's wire and body, each with its hash, a spent one with no times, and what its write found of it.
    pub fn push(&mut self, write: &'r RowWrite) {
        let row = write.stored_row();
        self.boots.push(Feed::Boot.keeps(row));
        self.visibles.push(write.visible());
        self.parents.push(write.parent().map(|parent| parent.canonical().as_str().as_bytes()));

        self.scopes.push(row.address().scope().as_str());
        self.types.push(row.type_decl().name());
        self.ids.push(row.address().key().id().canonical().as_str().as_bytes());
        self.seqs.push(row.seq().get().cast_signed());
        self.wires.push(row.wire().as_str().as_bytes());

        match row.state() {
            RowState::Present { hash, rc, ru } => {
                self.states.push("present");
                self.hashes.push(*hash.bytes());
                self.bodies.push(None);
                self.body_hashes.push(None);
                self.created.push(Some(rc.get().cast_signed()));
                self.updated.push(Some(ru.get().cast_signed()));
            }
            RowState::Dead { body, rc, ru } => {
                self.states.push("dead");
                self.hashes.push(*RowHash::new(row.wire()).bytes());
                self.bodies.push(body.as_ref().map(|body| body.as_str().as_bytes()));
                self.body_hashes.push(body.as_ref().map(|body| *RowHash::new(body).bytes()));
                self.created.push(Some(rc.get().cast_signed()));
                self.updated.push(Some(ru.get().cast_signed()));
            }
            RowState::Spent => {
                self.states.push("spent");
                self.hashes.push(*RowHash::new(row.wire()).bytes());
                self.bodies.push(None);
                self.body_hashes.push(None);
                self.created.push(None);
                self.updated.push(None);
            }
        }
    }

    // The fourteen arrays in the column order of `sync.rows`, from the query's first parameter.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query
            .bind(self.scopes)
            .bind(self.types)
            .bind(self.ids)
            .bind(self.seqs)
            .bind(self.states)
            .bind(self.wires)
            .bind(self.hashes)
            .bind(self.bodies)
            .bind(self.body_hashes)
            .bind(self.created)
            .bind(self.updated)
            .bind(self.boots)
            .bind(self.visibles)
            .bind(self.parents)
    }

    // A stored row as kept, each text it stores proven.
    pub fn decode(registry: &Registry, row: &PgRow) -> Result<StoredRow, StoreFault> {
        let scope: String = row.try_get("scope").map_err(store_fault)?;
        let type_name: String = row.try_get("type").map_err(store_fault)?;
        let id: Vec<u8> = row.try_get("id").map_err(store_fault)?;
        let seq: i64 = row.try_get("seq").map_err(store_fault)?;
        let state: String = row.try_get("state").map_err(store_fault)?;
        let body: Option<Vec<u8>> = row.try_get("body").map_err(store_fault)?;
        let body_hash: Option<Vec<u8>> = row.try_get("body_hash").map_err(store_fault)?;
        let rc: Option<i64> = row.try_get("rc").map_err(store_fault)?;
        let ru: Option<i64> = row.try_get("ru").map_err(store_fault)?;

        let scope = Column::new("sync.scopes.key").scope_key(&scope)?;
        let type_decl = Column::new("sync.rows.type").type_decl(registry, &type_name)?;
        let id = Column::new("sync.rows.id").record_id(&id)?;
        let seq = Column::new("sync.rows.seq").seq(seq)?;
        let (wire, hash) = Self::decode_wire(registry, row)?;

        let state = match (state.as_str(), rc, ru) {
            ("present", Some(rc), Some(ru)) => RowState::Present {
                hash,
                rc: Column::new("sync.rows.rc").epoch_ms(rc)?,
                ru: Column::new("sync.rows.ru").epoch_ms(ru)?,
            },
            ("dead", Some(rc), Some(ru)) => {
                let body = match (body, body_hash) {
                    (Some(body), Some(hash)) => {
                        let hash = Column::new("sync.rows.body_hash").row_hash(&hash)?;
                        Some(Self::prove(registry, row, "body", body, hash)?)
                    }
                    (None, None) => None,
                    (Some(_), None) => unreachable!("sync.rows keeps no body without its hash"),
                    (None, Some(_)) => unreachable!("sync.rows keeps no body's hash alone"),
                };
                RowState::Dead {
                    body,
                    rc: Column::new("sync.rows.rc").epoch_ms(rc)?,
                    ru: Column::new("sync.rows.ru").epoch_ms(ru)?,
                }
            }
            ("spent", None, None) => RowState::Spent,
            (state, rc, ru) => {
                unreachable!("sync.rows keeps no {state} row with rc {rc:?} and ru {ru:?}")
            }
        };

        let type_decl = Arc::clone(type_decl);
        Ok(StoredRow::loaded(scope, type_decl, id, seq, wire, state))
    }

    // A row's wire and the hash that proves it: of all its texts, the one a page reads.
    pub fn decode_wire(
        registry: &Registry,
        row: &PgRow,
    ) -> Result<(Canonical, RowHash), StoreFault> {
        let wire: Vec<u8> = row.try_get("wire").map_err(store_fault)?;
        let hash: Vec<u8> = row.try_get("hash").map_err(store_fault)?;

        let hash = Column::new("sync.rows.hash").row_hash(&hash)?;
        let wire = Self::prove(registry, row, "wire", wire, hash)?;
        Ok((wire, hash))
    }

    // A row's text as it was written, or the fault that says which row holds another.
    pub fn prove(
        registry: &Registry,
        row: &PgRow,
        column: &'static str,
        text: Vec<u8>,
        kept: RowHash,
    ) -> Result<Canonical, StoreFault> {
        let error = match Canonical::proven(text, kept) {
            Ok(text) => return Ok(text),
            Err(error) => error,
        };

        let scope: String = row.try_get("scope").map_err(store_fault)?;
        let scope = Column::new("sync.scopes.key").scope_key(&scope)?;
        let key = Self::decode_key(registry, row)?;
        let type_name = registry.type_decl_by_id(key.type_id()).name().into();
        Err(StoreFault::Fault(FaultCause::RowUnproven {
            row: Box::new(RowAddress::new(scope, key)),
            type_name,
            column,
            error: Box::new(error),
        }))
    }

    // A row's key, from its type and id columns alone.
    pub fn decode_key(registry: &Registry, row: &PgRow) -> Result<RecordKey, StoreFault> {
        let type_name: String = row.try_get("type").map_err(store_fault)?;
        let id: Vec<u8> = row.try_get("id").map_err(store_fault)?;

        let type_id = Column::new("sync.rows.type").type_id(registry, &type_name)?;
        let id = Column::new("sync.rows.id").record_id(&id)?;
        Ok(RecordKey::new(type_id, id))
    }
}

// Row writes' refs as one array of `rows_refs` entries, with each row's slice; a row naming none stays null.
pub struct RefColumns<'r> {
    registry: &'r Registry,
    entries: Vec<Vec<u8>>,
    firsts: Vec<Option<i32>>,
    lasts: Vec<Option<i32>>,
}

impl<'r> RefColumns<'r> {
    pub fn new(registry: &'r Registry) -> Self {
        Self {
            registry,
            entries: Vec::new(),
            firsts: Vec::new(),
            lasts: Vec::new(),
        }
    }

    // What a scope's row of the type is found by where the field names the id: the JCS of `[scope, type, field, id]`.
    pub fn entry(
        scope: &ScopeKey,
        type_decl: &TypeDecl,
        field: &FieldDecl,
        named: &RecordId,
    ) -> Canonical {
        let entry = [
            Json::String(scope.as_str().into()),
            Json::String(type_decl.name().into()),
            Json::String(field.name().into()),
            named.to_json(),
        ];
        Canonical::new(&Json::Array(Box::new(entry)))
    }

    // A row found in any overlay of the owner's where the field names the id: `[owner, "overlays", type, field, id]`.
    pub fn owned_entry(
        owner: &AccountId,
        type_decl: &TypeDecl,
        field: &FieldDecl,
        named: &RecordId,
    ) -> Canonical {
        let entry = [
            Json::String(owner.as_str().into()),
            Json::String("overlays".into()),
            Json::String(type_decl.name().into()),
            Json::String(field.name().into()),
            named.to_json(),
        ];
        Canonical::new(&Json::Array(Box::new(entry)))
    }

    // A row write's entries, in the order of its fields: each by its scope, and by its owner's where read owner-wide.
    pub fn entries(registry: &Registry, write: &RowWrite) -> Result<Vec<Canonical>, StoreFault> {
        let row = write.stored_row();
        row.check_registry(registry)?;

        let type_decl = row.type_decl();
        let scope = row.address().scope();

        let mut entries = Vec::new();
        for (field, named) in write.refs() {
            let Some(field) = type_decl.field_by_id(*field) else {
                unreachable!("a row's refs are fields of its type");
            };
            entries.push(Self::entry(scope, type_decl, field, named));

            // The row is of this registry, so every refusal left means a field not read owner-wide.
            let owner_wide = OwnerWideRef::new(registry, field).is_ok();
            match scope.place() {
                ScopePlace::Overlay { account, .. } if owner_wide => {
                    entries.push(Self::owned_entry(&account, type_decl, field, named));
                }
                ScopePlace::Overlay { .. } | ScopePlace::Product { .. } | ScopePlace::Tree(_) => {}
            }
        }
        Ok(entries)
    }

    pub fn push(&mut self, write: &RowWrite) -> Result<(), StoreFault> {
        let entries = Self::entries(self.registry, write)?;
        if entries.is_empty() {
            self.firsts.push(None);
            self.lasts.push(None);
            return Ok(());
        }

        let Ok(first) = i32::try_from(self.entries.len() + 1) else {
            unreachable!("a batch's rows name fewer refs than an array's subscripts reach");
        };
        self.entries.extend(entries.into_iter().map(|entry| entry.into_string().into_bytes()));
        let Ok(last) = i32::try_from(self.entries.len()) else {
            unreachable!("a batch's rows name fewer refs than an array's subscripts reach");
        };
        self.firsts.push(Some(first));
        self.lasts.push(Some(last));
        Ok(())
    }

    // The entries, then each row's first and last place, after the serials' six arrays.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query.bind(self.entries).bind(self.firsts).bind(self.lasts)
    }
}

// Row writes' peer serials as `sync.row_serials`' columns, each with its group's next to digest.
#[derive(Default)]
pub struct SerialColumns<'r> {
    scopes: Vec<&'r str>,
    types: Vec<&'r str>,
    ids: Vec<&'r [u8]>,
    fields: Vec<&'r str>,
    nexts: Vec<&'r [u8]>,
    serials: Vec<i64>,
}

impl<'r> SerialColumns<'r> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, write: &'r RowWrite) {
        let row = write.stored_row();
        let type_decl = row.type_decl();
        for peer in write.peer_serials() {
            let Some(field) = type_decl.field_by_id(peer.field()) else {
                unreachable!("a row's peer serials are fields of its type");
            };

            self.scopes.push(row.address().scope().as_str());
            self.types.push(type_decl.name());
            self.ids.push(row.address().key().id().canonical().as_str().as_bytes());
            self.fields.push(field.name());
            self.nexts.push(peer.next().as_str().as_bytes());
            self.serials.push(peer.serial().get().cast_signed());
        }
    }

    // The six arrays in the column order of `sync.row_serials`, after the rows' fourteen.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query
            .bind(self.scopes)
            .bind(self.types)
            .bind(self.ids)
            .bind(self.fields)
            .bind(self.nexts)
            .bind(self.serials)
    }
}

#[cfg(test)]
mod tests {
    use sqlx::Executor;
    use sync_core::errors::ForeignDeclaration;
    use sync_server::ports::store::{ScopeHead, Store};

    use super::*;
    use crate::measured::IndexReads;
    use crate::scopes::PgScopes;
    use crate::test_database::with_store;

    // 6,000 scopes and 60,000 unanalyzed rows, as an import leaves them: a slice reads an entry or two past bounds.
    #[tokio::test(flavor = "current_thread")]
    #[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
    async fn a_slice_reads_no_more_than_its_bounds_whatever_the_store_holds() {
        with_store("tool_reads", async |store, pool| {
            let fill = "
                insert into sync.scopes (key, kind, owner, state, seq, counters, digest, open, clock_ms)
                select 'acct:Account ' || i || '/probe', 'product', 'Account ' || i, 'alive', 1, '{}', sha256(''), false, 0
                from generate_series(1, 6000) i;
                insert into sync.rows (scope_id, type, id, seq, state, wire, hash, rc, ru, boot, visible)
                select s.id, 'lap', convert_to(to_json('lap' || n)::text, 'UTF8'), n, 'present',
                       case when s.id = 6000 and n <= 6 then convert_to(repeat('a', 1048576), 'UTF8') else '{}' end,
                       sha256('{}'), 1, 1, true, true
                from sync.scopes s, generate_series(1, 10) n";
            pool.execute(fill).await.unwrap();

            let mut reads = Vec::new();
            for statistics in ["", "analyze"] {
                pool.execute(statistics).await.unwrap();
                let mut session = pool.begin().await.unwrap();

                let slices = [
                    (RowMark::new(0, "", &[]), i64::MAX),
                    (RowMark::new(3000, "lap", b"\"lap5\""), i64::MAX),
                    (RowMark::new(5999, "lap", b"\"lap9\""), i64::MAX),
                    (RowMark::new(2999, "lap", b"\"lap9\""), 3000),
                ];
                for (after, through_scope) in slices {
                    let before = IndexReads::new(&mut session, "sync", &["rows"]).await;
                    let mut rows = PgRows::new(&mut session, store.registry());
                    let slice = rows.read_slice(&after, through_scope).await.unwrap().len();
                    let read = IndexReads::new(&mut session, "sync", &["rows"]).await;
                    reads.push(format!("{slice} rows of {}", read.since(&before)));
                }

                let before = IndexReads::new(&mut session, "sync", &["rows"]).await;
                let mut rows = PgRows::new(&mut session, store.registry());
                let held = rows.find_held_types(&["card", "day", "lap"]).await.unwrap();
                let read = IndexReads::new(&mut session, "sync", &["rows"]).await;
                reads.push(format!("{held:?} of {}", read.since(&before)));

                session.rollback().await.unwrap();
            }

            let mut session = pool.begin().await.unwrap();
            let before = IndexReads::new(&mut session, "sync", &["scopes"]).await;
            let mut scopes = PgScopes::new(&mut session, store.registry());
            let heads = scopes.read_slice(0).await.unwrap();
            let read = IndexReads::new(&mut session, "sync", &["scopes"]).await;
            reads.push(format!("{} heads of {}", heads.len(), read.since(&before)));

            assert_eq!(
                reads,
                [
                    "1000 rows of rows 1000",
                    "1000 rows of rows 1000",
                    "5 rows of rows 10",
                    "10 rows of rows 1000",
                    r#"{"lap"} of rows 1"#,
                    "1000 rows of rows 1001",
                    "1000 rows of rows 1000",
                    "5 rows of rows 11",
                    "10 rows of rows 1000",
                    r#"{"lap"} of rows 1"#,
                    "500 heads of scopes 501",
                ]
            );
        })
        .await;
    }

    #[test]
    fn a_write_of_another_registry_has_no_ref_entries_but_a_fault_naming_both() {
        let probe = include_str!("../../../../api-contract/sync/probe.registry.json");
        let next_version = probe.replacen(r#""version": 6"#, r#""version": 7"#, 1);
        let registry = Registry::load(&Json::parse(probe.as_bytes()).unwrap()).unwrap();
        let other_registry =
            Registry::load(&Json::parse(next_version.as_bytes()).unwrap()).unwrap();

        let overlay = ScopeHead::overlay(
            AccountId::new("John Doe").unwrap(),
            TreeId::new("b_00000001").unwrap(),
        );
        let oak = r#"{"t": "mark", "id": "oak", "f": {"opens": ["b_00000002", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1,
            "rc": 1000, "ru": 1000}"#;

        let write = |loaded: &Registry| {
            let row = SyncRow::decode(loaded, &Json::parse(oak.as_bytes()).unwrap()).unwrap();
            RowWrite::new(overlay.key().clone(), &row)
        };
        let entries = |written: &RowWrite| {
            let found = RefColumns::entries(&registry, written)?;
            Ok(found.iter().map(|entry| entry.as_str().to_owned()).collect::<Vec<_>>())
        };

        let own = entries(&write(&registry));
        let others = entries(&write(&other_registry));

        let foreign =
            ForeignDeclaration::new("mark", registry.fingerprint(), other_registry.fingerprint());
        let by_scope = r#"["acct:John Doe/overlay/b_00000001","mark","opens","b_00000002"]"#;
        let by_owner = r#"["John Doe","overlays","mark","opens","b_00000002"]"#;
        assert_eq!(own, Ok(vec![by_scope.to_owned(), by_owner.to_owned()]));
        assert_eq!(
            others,
            Err(StoreFault::Fault(FaultCause::ForeignRow(Box::new(foreign))))
        );
    }
}
