use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, PgPool, Postgres, Row, Transaction};
use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::digest::Digest;
use sync_core::id::{AccountId, AccountName, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::seq::{NameOrder, Seq};
use sync_server::ports::store::{Account, ScopeState};

use crate::activity::LegacyOp;
use crate::errors::{CopyError, StartError};
use crate::typed_tables::{RebuiltRow, TypedTable};

// The C++ server's database: its registry is the shared composition's roadmap registry, by which its tables are read.
pub struct SourceDatabase {
    pool: PgPool,
    registry: Arc<Registry>,
}

impl SourceDatabase {
    pub const REGISTRY: &'static [u8] =
        include_bytes!("../../../../../packages/api-contract/sync/roadmap.registry.json");

    // One session, read only, that keeps nothing once the copy ends.
    pub fn new(connect: PgConnectOptions) -> Result<SourceDatabase, StartError> {
        let unloaded = |cause: String| StartError::Registry {
            registry: "C++",
            cause,
        };
        let document =
            Json::parse(SourceDatabase::REGISTRY).map_err(|error| unloaded(error.to_string()))?;
        let registry = Registry::load(&document).map_err(|error| unloaded(error.to_string()))?;

        let pool = PgPoolOptions::new().max_connections(1).connect_lazy_with(connect);
        Ok(SourceDatabase {
            pool,
            registry: Arc::new(registry),
        })
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    // Everything the copy takes in one repeatable-read snapshot: scopes, rows, revisions, spent ids, ops, owners.
    pub async fn read(&self) -> Result<SourceSnapshot, CopyError> {
        let begin = "begin isolation level repeatable read read only";
        let begun = self.pool.begin_with(AssertSqlSafe(begin)).await;
        let mut snapshot = begun.map_err(|error| CopyError::source("snapshot", &error))?;

        let mut scopes = SourceDatabase::read_scopes(&mut snapshot).await?;

        for type_decl in self.registry.types() {
            let Some(table) = TypedTable::new(type_decl) else {
                let type_name = type_decl.name().into();
                return Err(CopyError::UntabledType { type_name });
            };
            table.read_rows(&mut snapshot, &mut scopes).await?;
            table.read_revisions(&mut snapshot, &mut scopes).await?;
        }
        self.read_spent(&mut snapshot, &mut scopes).await?;

        let ops = SourceDatabase::read_ops(&mut snapshot).await?;
        let owners = SourceDatabase::read_owners(&mut snapshot, &scopes).await?;

        snapshot.commit().await.map_err(|error| CopyError::source("snapshot", &error))?;

        Ok(SourceSnapshot {
            owners,
            scopes: scopes.into_values().collect(),
            ops,
        })
    }

    // Every roadmap scope's head: each account's product scope, every tree, and every overlay, by key.
    pub async fn read_scopes(
        snapshot: &mut Transaction<'static, Postgres>,
    ) -> Result<BTreeMap<String, SourceScope>, CopyError> {
        let unread_table = |error: sqlx::Error| CopyError::source("sync_scopes", &error);
        let heads = sqlx::query(
            "select key, owner::text as owner, state, seq, counters::text as counters, encode(digest, 'hex') as digest,
               open, dead_at
             from sync_scopes
             where (kind = 'product' and key like 'acct:%/roadmap') or kind in ('tree', 'overlay')
             order by key collate \"C\"",
        )
        .fetch_all(&mut **snapshot)
        .await
        .map_err(unread_table)?;

        let mut scopes = BTreeMap::new();
        for head in heads {
            let key: String = head.try_get("key").map_err(unread_table)?;
            let owner: String = head.try_get("owner").map_err(unread_table)?;
            let state: String = head.try_get("state").map_err(unread_table)?;
            let seq: i64 = head.try_get("seq").map_err(unread_table)?;
            let counters: String = head.try_get("counters").map_err(unread_table)?;
            let digest: String = head.try_get("digest").map_err(unread_table)?;
            let open: bool = head.try_get("open").map_err(unread_table)?;
            let dead_at: Option<i64> = head.try_get("dead_at").map_err(unread_table)?;

            let unread = |column: &str| CopyError::UnreadColumn {
                table: "sync_scopes",
                key: key.as_str().into(),
                column: column.into(),
            };
            let state = match (state.as_str(), dead_at) {
                ("alive", None) => ScopeState::Alive,
                ("dead", Some(at)) => ScopeState::Dead {
                    at: EpochMs::new(at.cast_unsigned()).ok_or_else(|| unread("dead_at"))?,
                },
                (_, _) => return Err(unread("state")),
            };
            let Ok(Value::Object(counted)) = serde_json::from_str::<Value>(&counters) else {
                return Err(unread("counters"));
            };
            let mut counted_types = BTreeMap::new();
            for (type_name, count) in counted {
                let count = count.as_u64().ok_or_else(|| unread("counters"))?;
                counted_types.insert(type_name.into_boxed_str(), count);
            }

            let scope = SourceScope::new(
                ScopeKey::parse(&key).map_err(|_| unread("key"))?,
                AccountId::new(&owner).map_err(|_| unread("owner"))?,
                state,
                Seq::new(seq.cast_unsigned()).ok_or_else(|| unread("seq"))?,
                counted_types,
                Digest::parse(&digest).map_err(|_| unread("digest"))?,
                open,
            );
            scopes.insert(key, scope);
        }

        Ok(scopes)
    }

    // Each scope's spent ids, thin as the C++ feed returns them, into the scope that spent them.
    pub async fn read_spent(
        &self,
        snapshot: &mut Transaction<'static, Postgres>,
        scopes: &mut BTreeMap<String, SourceScope>,
    ) -> Result<(), CopyError> {
        let unread_table = |error: sqlx::Error| CopyError::source("sync_spent", &error);
        let keys: Vec<&String> = scopes.keys().collect();
        let spent = sqlx::query(
            "select scope_key, type, id, born, life_stamp, seq from sync_spent
             where scope_key = any($1) order by scope_key collate \"C\", type collate \"C\", id collate \"C\"",
        )
        .bind(keys)
        .fetch_all(&mut **snapshot)
        .await
        .map_err(unread_table)?;

        for row in spent {
            let scope_key: String = row.try_get("scope_key").map_err(unread_table)?;
            let type_name: String = row.try_get("type").map_err(unread_table)?;
            let id: String = row.try_get("id").map_err(unread_table)?;
            let born: Option<String> = row.try_get("born").map_err(unread_table)?;
            let life_stamp: String = row.try_get("life_stamp").map_err(unread_table)?;
            let seq: i64 = row.try_get("seq").map_err(unread_table)?;

            let unread = |column: &str| CopyError::UnreadColumn {
                table: "sync_spent",
                key: format!("{scope_key} {type_name} {id}").into(),
                column: column.into(),
            };
            let type_decl = self.registry.type_decl(&type_name).ok_or_else(|| unread("type"))?;
            let table = TypedTable::new(type_decl).ok_or_else(|| unread("type"))?;
            let record_id = table.record_id(&id).ok_or_else(|| unread("id"))?;

            let life = [Json::String("dead".into()), Json::String(life_stamp.into())];
            let mut thin = BTreeMap::from([
                ("t".into(), Json::String(type_name.as_str().into())),
                ("id".into(), record_id),
                ("life".into(), Json::Array(Box::new(life))),
                (
                    "seq".into(),
                    Json::Number(Number::count(seq.cast_unsigned())),
                ),
            ]);
            if let Some(born) = born {
                thin.insert("born".into(), Json::String(born.into()));
            }

            let Some(scope) = scopes.get_mut(&scope_key) else {
                return Err(unread("scope_key"));
            };
            scope.add_spent(RebuiltRow::new(Json::Object(Object::new(thin))));
        }

        Ok(())
    }

    // The whole activity log, by tree and seq.
    pub async fn read_ops(
        snapshot: &mut Transaction<'static, Postgres>,
    ) -> Result<Vec<LegacyOp>, CopyError> {
        let unread_table = |error: sqlx::Error| CopyError::source("tree_ops", &error);
        let rows = sqlx::query(
            "select tree_id, seq, actor_id, op_id, kind, payload::text as payload,
               (extract(epoch from created_at) * 1000)::bigint as at
             from tree_ops order by tree_id collate \"C\", seq",
        )
        .fetch_all(&mut **snapshot)
        .await
        .map_err(unread_table)?;

        let mut ops = Vec::new();
        for row in rows {
            let op = LegacyOp::new(
                row.try_get("tree_id").map_err(unread_table)?,
                row.try_get("seq").map_err(unread_table)?,
                row.try_get("actor_id").map_err(unread_table)?,
                row.try_get("op_id").map_err(unread_table)?,
                row.try_get("kind").map_err(unread_table)?,
                row.try_get("payload").map_err(unread_table)?,
                row.try_get("at").map_err(unread_table)?,
            );
            ops.push(op);
        }

        Ok(ops)
    }

    // The account of every scope's owner: its id and the name it goes by.
    pub async fn read_owners(
        snapshot: &mut Transaction<'static, Postgres>,
        scopes: &BTreeMap<String, SourceScope>,
    ) -> Result<Vec<Account>, CopyError> {
        let unread_table = |error: sqlx::Error| CopyError::source("users", &error);
        let owner_ids: Vec<&str> = scopes.values().map(|scope| scope.owner.as_str()).collect();
        let users = sqlx::query(
            "select id::text as id, name from users where id::text = any($1) order by id::text collate \"C\"",
        )
        .bind(owner_ids)
        .fetch_all(&mut **snapshot)
        .await
        .map_err(unread_table)?;

        let mut owners = Vec::new();
        for user in users {
            let id: String = user.try_get("id").map_err(unread_table)?;
            let name: String = user.try_get("name").map_err(unread_table)?;

            let unread = |column: &str| CopyError::UnreadColumn {
                table: "users",
                key: id.as_str().into(),
                column: column.into(),
            };
            let account = AccountId::new(&id).map_err(|_| unread("id"))?;
            let name = AccountName::new(&name).map_err(|_| unread("name"))?;
            owners.push(Account::new(account, name, NameOrder::ZERO));
        }

        Ok(owners)
    }
}

// What a copy reads of the source, as it stood in one snapshot.
pub struct SourceSnapshot {
    owners: Vec<Account>,
    scopes: Vec<SourceScope>,
    ops: Vec<LegacyOp>,
}

impl SourceSnapshot {
    pub fn owners(&self) -> &[Account] {
        &self.owners
    }

    pub fn scopes(&self) -> &[SourceScope] {
        &self.scopes
    }

    pub fn ops(&self) -> &[LegacyOp] {
        &self.ops
    }

    // Each tree's scope, by tree id.
    pub fn trees(&self) -> BTreeMap<&str, &SourceScope> {
        let trees = self.scopes.iter().filter_map(|scope| {
            let tree = scope.key.as_str().strip_prefix("tree:")?;
            Some((tree, scope))
        });

        trees.collect()
    }
}

// One roadmap scope as the C++ server holds it: its head, its rows rebuilt, its spent ids thin, its kept revisions.
pub struct SourceScope {
    key: ScopeKey,
    owner: AccountId,
    state: ScopeState,
    seq: Seq,
    counters: BTreeMap<Box<str>, u64>,
    digest: Digest,
    open: bool,
    rows: Vec<RebuiltRow>,
    spent: Vec<RebuiltRow>,
    revisions: Vec<SourceRevision>,
}

impl SourceScope {
    // A head as the C++ server stored it, before its rows are read.
    pub fn new(
        key: ScopeKey,
        owner: AccountId,
        state: ScopeState,
        seq: Seq,
        counters: BTreeMap<Box<str>, u64>,
        digest: Digest,
        open: bool,
    ) -> SourceScope {
        SourceScope {
            key,
            owner,
            state,
            seq,
            counters,
            digest,
            open,
            rows: Vec::new(),
            spent: Vec::new(),
            revisions: Vec::new(),
        }
    }

    pub fn key(&self) -> &ScopeKey {
        &self.key
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn state(&self) -> ScopeState {
        self.state
    }

    pub fn seq(&self) -> Seq {
        self.seq
    }

    // The alive rows of each capped type the C++ server counted, by type name.
    pub fn counters(&self) -> &BTreeMap<Box<str>, u64> {
        &self.counters
    }

    // The digest the C++ server stored.
    pub fn digest(&self) -> Digest {
        self.digest
    }

    pub fn open(&self) -> bool {
        self.open
    }

    pub fn rows(&self) -> &[RebuiltRow] {
        &self.rows
    }

    pub fn spent(&self) -> &[RebuiltRow] {
        &self.spent
    }

    pub fn revisions(&self) -> &[SourceRevision] {
        &self.revisions
    }

    pub fn add_row(&mut self, row: RebuiltRow) {
        self.rows.push(row);
    }

    pub fn add_spent(&mut self, spent: RebuiltRow) {
        self.spent.push(spent);
    }

    pub fn add_revision(&mut self, revision: SourceRevision) {
        self.revisions.push(revision);
    }

    // What its rows come to, as the C++ server summed them: the hashes of the alive ones.
    pub fn rebuilt_digest(&self) -> Digest {
        let hashes = self.rows.iter().filter_map(RebuiltRow::hash);
        hashes.fold(Digest::ZERO, Digest::add_hash)
    }

    // Refused where its rows rebuilt come to another digest than the one the C++ server stored.
    pub fn prove(&self) -> Result<(), CopyError> {
        let rebuilt = self.rebuilt_digest();
        if rebuilt != self.digest {
            return Err(CopyError::Unproven {
                scope: self.key.clone(),
                stored: self.digest,
                rebuilt,
            });
        }

        Ok(())
    }

    // How many rows, dead and spent ids it holds of each type.
    pub fn counts(&self) -> BTreeMap<Box<str>, TypeCounts> {
        let mut counts: BTreeMap<Box<str>, TypeCounts> = BTreeMap::new();
        for row in &self.rows {
            let counted = counts.entry(row.type_name().into()).or_default();
            *counted = match row.is_alive() {
                true => counted.with_alive(1),
                false => counted.with_dead(1),
            };
        }
        for spent in &self.spent {
            let counted = counts.entry(spent.type_name().into()).or_default();
            *counted = counted.with_spent(1);
        }
        for revision in &self.revisions {
            let counted = counts.entry(revision.type_name.clone()).or_default();
            *counted = counted.with_revisions(1);
        }

        counts
    }
}

// A superseded head of a text field, kept beside the row it was replaced in.
pub struct SourceRevision {
    type_name: Box<str>,
    id: Canonical,
    field: Box<str>,
    rev: Seq,
    text: Box<str>,
}

impl SourceRevision {
    pub fn new(
        type_name: &str,
        id: Canonical,
        field: &str,
        rev: Seq,
        text: &str,
    ) -> SourceRevision {
        SourceRevision {
            type_name: type_name.into(),
            id,
            field: field.into(),
            rev,
            text: text.into(),
        }
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn id(&self) -> &Canonical {
        &self.id
    }

    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn rev(&self) -> Seq {
        self.rev
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

// How many entries of one type a scope holds: alive and dead rows, spent ids and kept revisions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TypeCounts {
    alive: u64,
    dead: u64,
    spent: u64,
    revisions: u64,
}

impl TypeCounts {
    pub fn with_alive(self, added: u64) -> TypeCounts {
        TypeCounts {
            alive: self.alive + added,
            ..self
        }
    }

    pub fn with_dead(self, added: u64) -> TypeCounts {
        TypeCounts {
            dead: self.dead + added,
            ..self
        }
    }

    pub fn with_spent(self, added: u64) -> TypeCounts {
        TypeCounts {
            spent: self.spent + added,
            ..self
        }
    }

    pub fn with_revisions(self, added: u64) -> TypeCounts {
        TypeCounts {
            revisions: self.revisions + added,
            ..self
        }
    }

    pub fn alive(self) -> u64 {
        self.alive
    }

    pub fn dead(self) -> u64 {
        self.dead
    }

    pub fn spent(self) -> u64 {
        self.spent
    }

    pub fn revisions(self) -> u64 {
        self.revisions
    }
}
