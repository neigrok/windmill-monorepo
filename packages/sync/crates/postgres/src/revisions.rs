use std::collections::BTreeSet;

use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{PgConnection, Postgres, Row};
use sync_core::declarations::registry::Registry;
use sync_core::digest::RowHash;
use sync_core::id::RecordKey;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{
    Batch, Revision, RevisionKey, RevisionRepository, RowAddress, TableWrite, TextField,
};

use crate::columns::Column;
use crate::errors::{ColumnError, store_fault};

// Superseded text heads with their archived metadata, in `sync.text_revisions`.
pub struct PgRevisions<'t> {
    connection: &'t mut PgConnection,
    registry: &'t Registry,
}

impl<'t> PgRevisions<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection, registry: &'t Registry) -> Self {
        Self {
            connection,
            registry,
        }
    }

    // Every kept revision, by field and rev, as a server state writes them.
    pub async fn find_all(&mut self) -> Result<Vec<Revision>, StoreFault> {
        let rows = sqlx::query(
            "select s.key as scope, v.type, v.id, v.field, v.rev, v.text, v.text_hash,
                    v.archive, v.archive_hash
             from sync.text_revisions v
             join sync.scopes s on s.id = v.scope_id
             order by s.key, v.type, v.id, v.field, v.rev",
        )
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(|row| RevisionColumns::decode(self.registry, row)).collect()
    }

    // Drops, puts, then each pruned field cut to its latest n, this batch's counted: one statement.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        if batch.revisions().is_empty() && batch.revision_prunes().is_empty() {
            return Ok(());
        }

        let mut columns = RevisionColumns::new(self.registry);
        for (key, write) in batch.revisions() {
            columns.push(key, write);
        }
        let mut pruned = TextFieldColumns::new(self.registry);
        let mut latest = Vec::new();
        for (field, kept) in batch.revision_prunes() {
            pruned.push(field);
            latest.push(i64::try_from(*kept).unwrap_or(i64::MAX));
        }

        let write = sqlx::query(
            "with written as (
               select *
               from unnest($1::text[], $2::text[], $3::bytea[], $4::text[], $5::bigint[],
                           $6::bytea[], $7::bytea[], $8::text[], $9::bytea[])
                    as w(scope, type, id, field, rev, text, text_hash, archive, archive_hash)
             ),
             pruned as (
               select *
               from unnest($10::text[], $11::text[], $12::bytea[], $13::text[], $14::bigint[])
                    as p(scope, type, id, field, latest)
             ),
             landed as (
               select p.scope, p.type, p.id, p.field, p.latest, v.rev
               from pruned p
               join sync.text_revisions v
                 on v.scope_id = (select s.id from sync.scopes s where s.key = p.scope)
                    and v.type = p.type and v.id = p.id and v.field = p.field
               where not exists (
                 select from written w
                 where (w.scope, w.type, w.id, w.field, w.rev)
                       = (p.scope, p.type, p.id, p.field, v.rev)
                   and w.text is null
               )
               union
               select p.scope, p.type, p.id, p.field, p.latest, w.rev
               from pruned p
               join written w
                 on (w.scope, w.type, w.id, w.field) = (p.scope, p.type, p.id, p.field)
               where w.text is not null
             ),
             past_latest as (
               select ranked.scope, ranked.type, ranked.id, ranked.field, ranked.rev
               from (
                 select l.*,
                        row_number() over (
                          partition by l.scope, l.type, l.id, l.field order by l.rev desc
                        ) as newer
                 from landed l
               ) as ranked
               where ranked.newer > ranked.latest
             ),
             removed as (
               delete from sync.text_revisions v
               using (
                 select w.scope, w.type, w.id, w.field, w.rev from written w where w.text is null
                 union
                 select x.scope, x.type, x.id, x.field, x.rev from past_latest x
               ) as d
               where v.scope_id = (select s.id from sync.scopes s where s.key = d.scope)
                 and v.type = d.type and v.id = d.id and v.field = d.field and v.rev = d.rev
             )
             insert into sync.text_revisions (scope_id, type, id, field, rev, text, text_hash,
                                              archive, archive_hash)
             select (select s.id from sync.scopes s where s.key = w.scope), w.type, w.id, w.field,
                    w.rev, w.text, w.text_hash, w.archive, w.archive_hash
             from written w
             where w.text is not null
               and not exists (
                 select from past_latest x
                 where (x.scope, x.type, x.id, x.field, x.rev)
                       = (w.scope, w.type, w.id, w.field, w.rev)
               )
             on conflict (scope_id, type, id, field, rev) do update set
               text = excluded.text, text_hash = excluded.text_hash,
               archive = excluded.archive, archive_hash = excluded.archive_hash",
        );
        let write = columns.bind(write);
        let write = pruned.bind(write).bind(latest);
        write.execute(&mut *self.connection).await.map_err(store_fault)?;

        Ok(())
    }

    // Every revision these scopes keep, counted before they are purged.
    pub async fn count(&mut self, scope_ids: &[i64]) -> Result<u64, StoreFault> {
        let counted: i64 = sqlx::query_scalar(
            "select count(*) from sync.text_revisions where scope_id = any($1::bigint[])",
        )
        .bind(scope_ids)
        .persistent(false)
        .fetch_one(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        Ok(Column::new("count(sync.text_revisions)").count(counted)?)
    }

    pub async fn purge(&mut self, scope_ids: &[i64]) -> Result<(), StoreFault> {
        sqlx::query("delete from sync.text_revisions where scope_id = any($1::bigint[])")
            .bind(scope_ids)
            .persistent(false)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

impl RevisionRepository for PgRevisions<'_> {
    // Each key once, in key order: the bases a join names.
    async fn find(&mut self, keys: &[RevisionKey]) -> Result<Vec<Revision>, StoreFault> {
        let wanted: BTreeSet<&RevisionKey> = keys.iter().collect();
        let mut fields = TextFieldColumns::new(self.registry);
        let mut revs = Vec::new();
        for key in wanted {
            fields.push(key.field());
            revs.push(key.rev().get().cast_signed());
        }

        let find = sqlx::query(
            "select k.scope, v.type, v.id, v.field, v.rev, v.text, v.text_hash,
                    v.archive, v.archive_hash
             from unnest($1::text[], $2::text[], $3::bytea[], $4::text[], $5::bigint[])
                  with ordinality as k(scope, type, id, field, rev, at)
             join sync.text_revisions v
               on v.scope_id = (select s.id from sync.scopes s where s.key = k.scope)
                  and v.type = k.type and v.id = k.id and v.field = k.field and v.rev = k.rev
             order by k.at",
        );
        let find = fields.bind(find).bind(revs);
        let rows = find.fetch_all(&mut *self.connection).await.map_err(store_fault)?;

        rows.iter().map(|row| RevisionColumns::decode(self.registry, row)).collect()
    }
}

// Text fields as the key columns of `sync.text_revisions` short of its rev, one array each.
pub struct TextFieldColumns<'k> {
    registry: &'k Registry,
    scopes: Vec<&'k str>,
    types: Vec<&'k str>,
    ids: Vec<&'k [u8]>,
    fields: Vec<&'k str>,
}

impl<'k> TextFieldColumns<'k> {
    pub fn new(registry: &'k Registry) -> Self {
        Self {
            registry,
            scopes: Vec::new(),
            types: Vec::new(),
            ids: Vec::new(),
            fields: Vec::new(),
        }
    }

    pub fn push(&mut self, field: &'k TextField) {
        let row = field.row();
        let type_decl = self.registry.type_decl_by_id(row.key().type_id());
        let Some(field_decl) = type_decl.field_by_id(field.field()) else {
            unreachable!("a text field is its type's own");
        };

        self.scopes.push(row.scope().as_str());
        self.types.push(type_decl.name());
        self.ids.push(row.key().id().canonical().as_str().as_bytes());
        self.fields.push(field_decl.name());
    }

    // The four arrays in the column order of `sync.text_revisions`, from the query's first one.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query.bind(self.scopes).bind(self.types).bind(self.ids).bind(self.fields)
    }
}

// Revision writes as `sync.text_revisions`' columns, and read back; a dropped one holds no text.
pub struct RevisionColumns<'k> {
    fields: TextFieldColumns<'k>,
    revs: Vec<i64>,
    texts: Vec<Option<&'k [u8]>>,
    text_hashes: Vec<Option<[u8; 32]>>,
    archives: Vec<Option<String>>,
    archive_hashes: Vec<Option<[u8; 32]>>,
}

impl<'k> RevisionColumns<'k> {
    pub fn new(registry: &'k Registry) -> Self {
        Self {
            fields: TextFieldColumns::new(registry),
            revs: Vec::new(),
            texts: Vec::new(),
            text_hashes: Vec::new(),
            archives: Vec::new(),
            archive_hashes: Vec::new(),
        }
    }

    // A kept revision's text as UTF-8 bytes, since a text column refuses U+0000, each text with its hash.
    pub fn push(&mut self, key: &'k RevisionKey, write: &'k TableWrite<Revision>) {
        self.fields.push(key.field());
        self.revs.push(key.rev().get().cast_signed());

        match write {
            TableWrite::Put(revision) => {
                let text = revision.text().as_bytes();
                self.texts.push(Some(text));
                self.text_hashes.push(Some(*RowHash::sha256(text).bytes()));

                let archive = Canonical::new(&Json::Object(revision.archive().clone()));
                self.archives.push(Some(archive.as_str().to_string()));
                self.archive_hashes.push(Some(*RowHash::new(&archive).bytes()));
            }
            TableWrite::Delete => {
                self.texts.push(None);
                self.text_hashes.push(None);
                self.archives.push(None);
                self.archive_hashes.push(None);
            }
        }
    }

    // The nine arrays in the column order of `sync.text_revisions`, from the query's first one.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        self.fields
            .bind(query)
            .bind(self.revs)
            .bind(self.texts)
            .bind(self.text_hashes)
            .bind(self.archives)
            .bind(self.archive_hashes)
    }

    // A revision as it was kept, its text and its archive each proven.
    pub fn decode(registry: &Registry, row: &PgRow) -> Result<Revision, StoreFault> {
        let scope: String = row.try_get("scope").map_err(store_fault)?;
        let type_name: String = row.try_get("type").map_err(store_fault)?;
        let id: Vec<u8> = row.try_get("id").map_err(store_fault)?;
        let field: String = row.try_get("field").map_err(store_fault)?;
        let rev: i64 = row.try_get("rev").map_err(store_fault)?;
        let text: Vec<u8> = row.try_get("text").map_err(store_fault)?;
        let text_hash: Vec<u8> = row.try_get("text_hash").map_err(store_fault)?;
        let archive: String = row.try_get("archive").map_err(store_fault)?;
        let archive_hash: Vec<u8> = row.try_get("archive_hash").map_err(store_fault)?;

        let scope = Column::new("sync.scopes.key").scope_key(&scope)?;
        let type_decl = Column::new("sync.text_revisions.type").type_decl(registry, &type_name)?;
        let id = Column::new("sync.text_revisions.id").record_id(&id)?;
        let Some(field) = type_decl.field(&field) else {
            return Err(ColumnError::UndeclaredField {
                column: "sync.text_revisions.field",
                type_name,
                field,
            }
            .into());
        };
        let rev = Column::new("sync.text_revisions.rev").seq(rev)?;
        let text = Column::new("sync.text_revisions.text").proven(text, &text_hash)?;

        let archive_column = Column::new("sync.text_revisions.archive");
        let archive = archive_column.proven(archive.into_bytes(), &archive_hash)?;
        let Json::Object(archive) = archive_column.json(&archive)? else {
            return Err(archive_column.unexpected(archive, "an object").into());
        };

        let row = RowAddress::new(scope, RecordKey::new(type_decl.id(), id));
        let key = RevisionKey::new(TextField::new(row, field.id()), rev);
        Ok(Revision::new(key, &text, archive))
    }
}
