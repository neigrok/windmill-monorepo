use std::collections::BTreeSet;

use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Row};
use sync_core::declarations::registry::Registry;
use sync_core::digest::RowHash;
use sync_core::id::RecordKey;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{
    Batch, Revision, RevisionKey, RevisionRepository, RowAddress, TableWrite, TextField,
};
use sync_server::revisions::RevisionPrune;

use crate::columns::Column;
use crate::errors::{ColumnError, store_fault};

// Superseded text heads with their archived metadata, in `sync.text_revisions`.
pub struct PgRevisions<'t> {
    connection: &'t mut PgConnection,
    registry: &'t Registry,
}

impl<'t> PgRevisions<'t> {
    const PAST_NOTHING: &'static str = "past as (select w.* from written w where false)";

    // Each pruned field's own range of the key, past its latest n by rev.
    const PAST_LATEST: &'static str = "
             pruned as (
               select *
               from unnest($15::text[], $16::text[], $17::bytea[], $18::text[], $19::bigint[])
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
             past as (
               select ranked.scope, ranked.type, ranked.id, ranked.field, ranked.rev
               from (
                 select l.*,
                        row_number() over (
                          partition by l.scope, l.type, l.id, l.field order by l.rev desc
                        ) as newer
                 from landed l
               ) as ranked
               where ranked.newer > ranked.latest
             )";

    // `BudgetPrune::find_past` over each scope's whole range of the key, which holds all it weighs, forgotten texts aside.
    const PAST_BUDGET: &'static str = "
             replaced as (
               select *
               from unnest($15::text[], $16::text[], $17::bytea[], $18::text[])
                    as r(scope, type, id, field)
             ),
             landed as (
               select r.scope, v.type, v.id, v.field, v.rev, v.archived_at, v.text_bytes
               from (select distinct scope from replaced) as r
               cross join lateral (
                 select * from sync.text_revisions v
                 where v.scope_id = (select s.id from sync.scopes s where s.key = r.scope)
                 offset 0
               ) as v
               where not exists (
                 select from written w
                 where (w.scope, w.type, w.id, w.field, w.rev)
                       = (r.scope, v.type, v.id, v.field, v.rev)
               )
               and not exists (
                 select from forgotten g
                 where (g.scope, g.type, g.id, g.field) = (r.scope, v.type, v.id, v.field)
               )
               union all
               select w.scope, w.type, w.id, w.field, w.rev, w.archived_at, octet_length(w.text)
               from written w
               where w.text is not null and w.scope in (select r.scope from replaced r)
             ),
             ranked as (
               select l.*,
                      r.field is not null and row_number() over (
                        partition by l.scope, l.type, l.id, l.field
                        order by l.archived_at desc, l.rev desc
                      ) > $19 as past_field
               from landed l
               left join replaced r
                 on (r.scope, r.type, r.id, r.field) = (l.scope, l.type, l.id, l.field)
             ),
             weighed as (
               select ranked.*,
                      row_number() over newest_first as scope_count,
                      sum(ranked.text_bytes) over newest_first as scope_bytes
               from ranked
               window newest_first as (
                 partition by ranked.scope, ranked.past_field
                 order by ranked.archived_at desc, ranked.rev desc,
                          ranked.type collate \"C\", ranked.id, ranked.field collate \"C\"
                 rows unbounded preceding
               )
             ),
             past as (
               select w.scope, w.type, w.id, w.field, w.rev
               from weighed w
               where w.past_field or w.scope_count > $20 or w.scope_bytes > $21
                  or w.archived_at < $22
             )";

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
                    v.archive, v.archive_hash, v.archived_at
             from sync.text_revisions v
             join sync.scopes s on s.id = v.scope_id
             order by s.key, v.type, v.id, v.field, v.rev",
        )
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(|row| RevisionColumns::decode(self.registry, row)).collect()
    }

    // Drops and puts, then the texts forgotten whole, then the prune's cut of what that leaves: one statement.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        if !batch.writes_revisions() {
            return Ok(());
        }

        let mut columns = RevisionColumns::new(self.registry);
        for (key, write) in batch.revisions() {
            columns.push(key, write);
        }
        let mut forgotten = TextFieldColumns::new(self.registry);
        for field in batch.forgotten_texts() {
            forgotten.push(field);
        }
        let write_past = |past: &str| {
            let statement = RevisionColumns::write_statement(past);
            forgotten.bind(columns.bind(sqlx::query(AssertSqlSafe(statement))))
        };

        let write = match batch.revision_prune() {
            None => write_past(Self::PAST_NOTHING),
            Some(RevisionPrune::Latest(latest_by_field)) => {
                let mut pruned = TextFieldColumns::new(self.registry);
                let mut latest = Vec::new();
                for (field, kept) in latest_by_field {
                    pruned.push(field);
                    latest.push(i64::try_from(*kept).unwrap_or(i64::MAX));
                }

                pruned.bind(write_past(Self::PAST_LATEST)).bind(latest)
            }
            Some(RevisionPrune::Within(prune)) => {
                let mut replaced = TextFieldColumns::new(self.registry);
                for field in prune.replaced() {
                    replaced.push(field);
                }
                let budget = prune.budget();
                let bytes_per_scope = budget.bytes_per_scope().get();
                let since = prune.horizon().map(|horizon| horizon.at().get().cast_signed());

                replaced
                    .bind(write_past(Self::PAST_BUDGET))
                    .bind(i64::try_from(budget.latest_per_field()).unwrap_or(i64::MAX))
                    .bind(i64::try_from(budget.latest_per_scope()).unwrap_or(i64::MAX))
                    .bind(i64::try_from(bytes_per_scope).unwrap_or(i64::MAX))
                    .bind(since)
            }
        };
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
                    v.archive, v.archive_hash, v.archived_at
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
    archived_ats: Vec<Option<i64>>,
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
            archived_ats: Vec::new(),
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
                self.archived_ats.push(Some(revision.archived_at().get().cast_signed()));
            }
            TableWrite::Delete => {
                self.texts.push(None);
                self.text_hashes.push(None);
                self.archives.push(None);
                self.archive_hashes.push(None);
                self.archived_ats.push(None);
            }
        }
    }

    // The ten arrays in the column order of `sync.text_revisions`, from the query's first one.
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
            .bind(self.archived_ats)
    }

    // Drops, puts, and removes each forgotten text's own range and what `past` names; `offset 0` keeps a lookup a probe.
    pub fn write_statement(past: &str) -> String {
        format!(
            "with forgotten as (
               select *
               from unnest($11::text[], $12::text[], $13::bytea[], $14::text[])
                    as g(scope, type, id, field)
             ),
             written as (
               select *
               from unnest($1::text[], $2::text[], $3::bytea[], $4::text[], $5::bigint[],
                           $6::bytea[], $7::bytea[], $8::text[], $9::bytea[], $10::bigint[])
                    as w(scope, type, id, field, rev, text, text_hash, archive, archive_hash,
                         archived_at)
               where not exists (
                 select from forgotten g
                 where (g.scope, g.type, g.id, g.field) = (w.scope, w.type, w.id, w.field)
               )
             ),
             {past},
             removed as (
               delete from sync.text_revisions
               where ctid = any(array(
                 select f.place
                 from (
                   select w.scope, w.type, w.id, w.field, w.rev from written w where w.text is null
                   union
                   select x.scope, x.type, x.id, x.field, x.rev from past x
                 ) as d
                 cross join lateral (
                   select v.ctid as place from sync.text_revisions v
                   where v.scope_id = (select s.id from sync.scopes s where s.key = d.scope)
                     and v.type = d.type and v.id = d.id and v.field = d.field and v.rev = d.rev
                   offset 0
                 ) as f
                 union all
                 select f.place
                 from forgotten g
                 cross join lateral (
                   select v.ctid as place from sync.text_revisions v
                   where v.scope_id = (select s.id from sync.scopes s where s.key = g.scope)
                     and v.type = g.type and v.id = g.id and v.field = g.field
                   offset 0
                 ) as f
               ))
             )
             insert into sync.text_revisions (scope_id, type, id, field, rev, text, text_hash,
                                              archive, archive_hash, archived_at)
             select (select s.id from sync.scopes s where s.key = w.scope), w.type, w.id, w.field,
                    w.rev, w.text, w.text_hash, w.archive, w.archive_hash, w.archived_at
             from written w
             where w.text is not null
               and not exists (
                 select from past x
                 where (x.scope, x.type, x.id, x.field, x.rev)
                       = (w.scope, w.type, w.id, w.field, w.rev)
               )
             on conflict (scope_id, type, id, field, rev) do update set
               text = excluded.text, text_hash = excluded.text_hash,
               archive = excluded.archive, archive_hash = excluded.archive_hash,
               archived_at = excluded.archived_at"
        )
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
        let archived_at: i64 = row.try_get("archived_at").map_err(store_fault)?;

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
        let archive = archive_column.json(&archive)?;
        let found = archive.kind();
        let Json::Object(archive) = archive else {
            return Err(archive_column.unexpected(found.into(), "an object").into());
        };
        let archived_at = Column::new("sync.text_revisions.archived_at").epoch_ms(archived_at)?;

        let row = RowAddress::new(scope, RecordKey::new(type_decl.id(), id));
        let key = RevisionKey::new(TextField::new(row, field.id()), rev);
        Ok(Revision::new(key, &text, archive, archived_at))
    }
}
