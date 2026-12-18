use std::collections::BTreeMap;
use std::sync::Arc;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, PgPool, Postgres, Row, Transaction};
use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::digest::Digest;
use sync_core::id::{AccountId, AccountName, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::seq::Seq;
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

    // Everything the copy takes, in one repeatable-read snapshot: every roadmap scope with its rows as the C++ feed
    // returns them, its spent ids and its kept revisions; the activity log; the owners' names.
    pub async fn read(&self) -> Result<SourceSnapshot, CopyError> {
        let begin = "begin isolation level repeatable read read only";
        let begun = self.pool.begin_with(AssertSqlSafe(begin)).await;
        let mut snapshot = begun.map_err(|error| CopyError::source("snapshot", &error))?;

        let mut scopes = SourceDatabase::read_scopes(&mut snapshot).await?;
        let keys: Vec<String> = scopes.keys().map(|key| key.as_str().to_owned()).collect();

        for type_decl in self.registry.types() {
            let Some(table) = TypedTable::new(type_decl) else {
                let type_name = type_decl.name().into();
                return Err(CopyError::UntabledType { type_name });
            };

            let rows = sqlx::query(AssertSqlSafe(table.rows_statement()))
                .bind(&keys)
                .fetch_all(&mut *snapshot)
                .await
                .map_err(|error| CopyError::source("a typed table", &error))?;
            for row in rows {
                let scope_text: String = row.get("scope_key");
                let columns: String = row.get("columns");
                let unread = |column: &str| CopyError::UnreadColumn {
                    table: table.table(),
                    scope: scope_text.as_str().into(),
                    column: column.into(),
                };

                let columns = Json::parse(columns.as_bytes()).map_err(|_| unread("row"))?;
                let rebuilt = table.rebuilt_row(&columns).map_err(|column| unread(&column))?;
                let Some(scope) =
                    scopes.values_mut().find(|scope| scope.key.as_str() == scope_text)
                else {
                    return Err(unread("scope_key"));
                };
                scope.rows.push(rebuilt);
            }

            let Some(statement) = table.revisions_statement() else {
                continue;
            };
            let revisions = sqlx::query(AssertSqlSafe(statement))
                .bind(&keys)
                .fetch_all(&mut *snapshot)
                .await
                .map_err(|error| CopyError::source("a revisions table", &error))?;
            for revision in revisions {
                let scope_text: String = revision.get("scope_key");
                let id: String = revision.get("id");
                let rev: i64 = revision.get("rev");
                let unread = |column: &str| CopyError::UnreadColumn {
                    table: table.table(),
                    scope: scope_text.as_str().into(),
                    column: column.into(),
                };

                let id = table.record_id(&id).ok_or_else(|| unread("id"))?;
                let rev = Seq::new(rev.cast_unsigned()).ok_or_else(|| unread("rev"))?;
                let kept = SourceRevision {
                    type_name: table.type_decl().name().into(),
                    id: Canonical::new(&id),
                    field: revision.get::<String, _>("field").into(),
                    rev,
                    text: revision.get::<String, _>("text").into(),
                };
                let Some(scope) =
                    scopes.values_mut().find(|scope| scope.key.as_str() == scope_text)
                else {
                    return Err(unread("scope_key"));
                };
                scope.revisions.push(kept);
            }
        }

        let spent = sqlx::query(
            "select scope_key, type, id, born, life_stamp, seq from sync_spent
             where scope_key = any($1) order by scope_key collate \"C\", type collate \"C\", id collate \"C\"",
        )
        .bind(&keys)
        .fetch_all(&mut *snapshot)
        .await
        .map_err(|error| CopyError::source("sync_spent", &error))?;
        for row in spent {
            let scope_text: String = row.get("scope_key");
            let type_name: String = row.get("type");
            let unread = |column: &str| CopyError::UnreadColumn {
                table: "sync_spent",
                scope: scope_text.as_str().into(),
                column: column.into(),
            };

            let type_decl = self.registry.type_decl(&type_name).ok_or_else(|| unread("type"))?;
            let table = TypedTable::new(type_decl).ok_or_else(|| unread("type"))?;
            let id = table.record_id(&row.get::<String, _>("id")).ok_or_else(|| unread("id"))?;
            let born: Option<String> = row.get("born");
            let life_stamp: String = row.get("life_stamp");
            let seq: i64 = row.get("seq");

            let mut thin = BTreeMap::from([
                ("t".into(), Json::String(type_name.as_str().into())),
                ("id".into(), id),
                (
                    "life".into(),
                    Json::Array(Box::new([
                        Json::String("dead".into()),
                        Json::String(life_stamp.into()),
                    ])),
                ),
                (
                    "seq".into(),
                    Json::Number(Number::count(seq.cast_unsigned())),
                ),
            ]);
            if let Some(born) = born {
                thin.insert("born".into(), Json::String(born.into()));
            }
            let Some(scope) = scopes.values_mut().find(|scope| scope.key.as_str() == scope_text)
            else {
                return Err(unread("scope_key"));
            };
            scope.spent.push(RebuiltRow::new(Json::Object(Object::new(thin))));
        }

        let ops = sqlx::query(
            "select tree_id, seq, actor_id, op_id, kind, payload::text as payload,
               (extract(epoch from created_at) * 1000)::bigint as at
             from tree_ops order by tree_id collate \"C\", seq",
        )
        .fetch_all(&mut *snapshot)
        .await
        .map_err(|error| CopyError::source("tree_ops", &error))?;
        let ops: Vec<LegacyOp> = ops
            .iter()
            .map(|op| {
                LegacyOp::new(
                    op.get("tree_id"),
                    op.get("seq"),
                    op.get("actor_id"),
                    op.get("op_id"),
                    op.get("kind"),
                    op.get("payload"),
                    op.get("at"),
                )
            })
            .collect();

        let owner_ids: Vec<String> =
            scopes.values().map(|scope| scope.owner.as_str().to_owned()).collect();
        let users = sqlx::query(
            "select id::text as id, name from users where id::text = any($1) order by id::text collate \"C\"",
        )
        .bind(&owner_ids)
        .fetch_all(&mut *snapshot)
        .await
        .map_err(|error| CopyError::source("users", &error))?;
        let mut owners = Vec::new();
        for user in users {
            let id: String = user.get("id");
            let name: String = user.get("name");
            let unread = |column: &'static str| CopyError::UnreadOwner {
                owner: id.as_str().into(),
                column,
            };

            let account = AccountId::new(&id).map_err(|_| unread("id"))?;
            let name = AccountName::new(&name).map_err(|_| unread("name"))?;
            owners.push(Account::new(account, name));
        }

        snapshot.commit().await.map_err(|error| CopyError::source("snapshot", &error))?;

        Ok(SourceSnapshot {
            owners,
            scopes: scopes.into_values().collect(),
            ops,
        })
    }

    // Every roadmap scope: each account's product scope, every tree, and every overlay, in key order.
    pub async fn read_scopes(
        snapshot: &mut Transaction<'static, Postgres>,
    ) -> Result<BTreeMap<String, SourceScope>, CopyError> {
        let heads = sqlx::query(
            "select key, owner::text as owner, state, seq, encode(digest, 'hex') as digest, open, dead_at
             from sync_scopes
             where (kind = 'product' and key like 'acct:%/roadmap') or kind in ('tree', 'overlay')
             order by key collate \"C\"",
        )
        .fetch_all(&mut **snapshot)
        .await
        .map_err(|error| CopyError::source("sync_scopes", &error))?;

        let mut scopes = BTreeMap::new();
        for head in heads {
            let key: String = head.get("key");
            let unread = |column: &'static str| CopyError::UnreadScope {
                key: key.as_str().into(),
                column,
            };

            let owner: String = head.get("owner");
            let state: String = head.get("state");
            let seq: i64 = head.get("seq");
            let digest: String = head.get("digest");
            let dead_at: Option<i64> = head.get("dead_at");

            let state = match (state.as_str(), dead_at) {
                ("alive", None) => ScopeState::Alive,
                ("dead", Some(at)) => ScopeState::Dead {
                    at: EpochMs::new(at.cast_unsigned()).ok_or_else(|| unread("dead_at"))?,
                },
                (_, _) => return Err(unread("state")),
            };
            let scope = SourceScope {
                key: ScopeKey::parse(&key).map_err(|_| unread("key"))?,
                owner: AccountId::new(&owner).map_err(|_| unread("owner"))?,
                state,
                seq: Seq::new(seq.cast_unsigned()).ok_or_else(|| unread("seq"))?,
                digest: Digest::parse(&digest).map_err(|_| unread("digest"))?,
                open: head.get("open"),
                rows: Vec::new(),
                spent: Vec::new(),
                revisions: Vec::new(),
            };
            scopes.insert(key, scope);
        }

        Ok(scopes)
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

    // Each tree it holds with its owner, by tree id, and whether it is alive.
    pub fn trees(&self) -> BTreeMap<&str, (&AccountId, bool)> {
        let trees = self.scopes.iter().filter_map(|scope| {
            let tree = scope.key.as_str().strip_prefix("tree:")?;
            let alive = scope.state == ScopeState::Alive;
            Some((tree, (&scope.owner, alive)))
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
    digest: Digest,
    open: bool,
    rows: Vec<RebuiltRow>,
    spent: Vec<RebuiltRow>,
    revisions: Vec<SourceRevision>,
}

impl SourceScope {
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

    // What its rows come to, as the C++ server summed them: the hashes of the alive ones.
    pub fn rebuilt_digest(&self) -> Digest {
        let hashes = self.rows.iter().filter_map(RebuiltRow::hash);
        hashes.fold(Digest::ZERO, Digest::add_hash)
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
