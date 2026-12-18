use std::collections::{BTreeMap, BTreeSet};

use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{PgConnection, Postgres, Row};
use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::errors::IdError;
use sync_core::id::{AccountId, ScopeKey, ScopePlace, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::limits::TOOL_SLICE_SCOPES;
use sync_core::number::Number;
use sync_core::stamp::{Actor, ServerStamp, Stamp};
use sync_server::access::Writable;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::ClockFloor;
use sync_server::ports::store::{
    Batch, Dated, HeldScope, LockMode, ScopeHead, ScopeLocks, ScopeRepository, ScopeState,
};

use crate::columns::Column;
use crate::errors::{NamedBy, lock_fault, store_fault};

// The scopes' heads, in `sync.scopes`.
pub struct PgScopes<'t> {
    connection: &'t mut PgConnection,
    registry: &'t Registry,
}

impl<'t> PgScopes<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection, registry: &'t Registry) -> Self {
        Self {
            connection,
            registry,
        }
    }

    // Whether the account owns a scope, alive or dead: one `exists` on `scopes_owned`.
    pub async fn holds_owned(&mut self, owner: &AccountId) -> Result<bool, StoreFault> {
        sqlx::query_scalar("select exists (select from sync.scopes where owner = $1)")
            .bind(owner.as_str())
            .fetch_one(&mut *self.connection)
            .await
            .map_err(store_fault)
    }

    pub async fn find_clock_floor(&mut self) -> Result<ClockFloor, StoreFault> {
        let ms: i64 = sqlx::query_scalar("select coalesce(max(clock_ms), 0) from sync.scopes")
            .fetch_one(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        let ms = Column::new("sync.scopes.clock_ms").count(ms)?;
        Ok(ClockFloor::new(ms))
    }

    // Every head in key order, as a server state writes them.
    pub async fn find_all(&mut self) -> Result<Vec<ScopeHead>, StoreFault> {
        let rows = sqlx::query(
            "select key, kind::text as kind, owner, governor_scope, governor_type, seq,
                    counters::text, encode(digest, 'hex') as digest, open, clock_ms,
                    state::text as state, dead_at
             from sync.scopes
             order by key",
        )
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(|row| ScopeColumns::decode(self.registry, row)).collect()
    }

    // The next heads after this one by interned id, at most `TOOL_SLICE_SCOPES`, each read or why it is none.
    pub async fn read_slice(&mut self, after_id: i64) -> Result<Vec<SlicedHead>, StoreFault> {
        let rows = sqlx::query(
            "select id, key, kind::text as kind, owner, tree, governor_scope, governor_type, seq,
                    counters::text, encode(digest, 'hex') as digest, open, clock_ms,
                    state::text as state, dead_at
             from sync.scopes
             where id > $1
             order by id
             limit $2",
        )
        .bind(after_id)
        .bind(i64::try_from(TOOL_SLICE_SCOPES).unwrap_or(i64::MAX))
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(|row| SlicedHead::new(self.registry, row)).collect()
    }

    // Whether the store holds a head, its scope dead or purged with the rest: each is one it ever had.
    pub async fn holds_any(&mut self) -> Result<bool, StoreFault> {
        sqlx::query_scalar("select exists (select from sync.scopes)")
            .fetch_one(&mut *self.connection)
            .await
            .map_err(store_fault)
    }

    // The batch's heads, each written whole over the stored one.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        if batch.scopes().is_empty() {
            return Ok(());
        }

        let mut columns = ScopeColumns::new(self.registry);
        for head in batch.scopes().values() {
            columns.push(head.key(), Some(head));
        }

        let upsert = sqlx::query(
            "insert into sync.scopes (key, kind, owner, tree, governor_scope, governor_type, state,
                                      seq, counters, digest, open, clock_ms, dead_at)
             select w.key, w.kind::sync.scope_kind, w.owner, w.tree, w.governor_scope,
                    w.governor_type, w.state::sync.scope_state, w.seq, w.counters::jsonb,
                    decode(w.digest, 'hex'), w.open, w.clock_ms, w.dead_at
             from unnest($1::text[], $2::text[], $3::text[], $4::text[], $5::text[], $6::text[],
                         $7::text[], $8::bigint[], $9::text[], $10::text[], $11::boolean[],
                         $12::bigint[], $13::bigint[])
                  as w(key, kind, owner, tree, governor_scope, governor_type, state, seq, counters,
                       digest, open, clock_ms, dead_at)
             on conflict (key) do update set
               kind = excluded.kind, owner = excluded.owner, tree = excluded.tree,
               governor_scope = excluded.governor_scope, governor_type = excluded.governor_type,
               state = excluded.state, seq = excluded.seq, counters = excluded.counters,
               digest = excluded.digest, open = excluded.open, clock_ms = excluded.clock_ms,
               dead_at = excluded.dead_at",
        );
        columns.bind(upsert).execute(&mut *self.connection).await.map_err(store_fault)?;

        Ok(())
    }

    // The heads an erasure's purge ends, deleted once their rows and revisions are.
    pub async fn delete_erased(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        let erased = batch.erased_scopes();
        if erased.is_empty() {
            return Ok(());
        }

        let keys: Vec<&str> = erased.into_iter().map(ScopeKey::as_str).collect();
        sqlx::query("delete from sync.scopes where key = any($1::text[])")
            .bind(keys)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }

    // The interned ids of these keys: a statement over whole scopes is planned for the very ones it
    // reads, so a small scope beside large ones never costs the table.
    pub async fn find_ids(&mut self, keys: &BTreeSet<ScopeKey>) -> Result<Vec<i64>, StoreFault> {
        let keys: Vec<&str> = keys.iter().map(ScopeKey::as_str).collect();

        sqlx::query_scalar("select id from sync.scopes where key = any($1::text[]) order by id")
            .bind(keys)
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)
    }

    // The interned ids of these keys' alive scopes in key order, each key probed alone so no plan walks the table.
    pub async fn find_alive_ids(&mut self, keys: &[ScopeKey]) -> Result<Vec<i64>, StoreFault> {
        let asked: BTreeSet<&str> = keys.iter().map(ScopeKey::as_str).collect();
        let keys: Vec<&str> = asked.into_iter().collect();

        sqlx::query_scalar(
            "select s.id from unnest($1::text[]) as k(key)
             cross join lateral (
               select s.id, s.key from sync.scopes s where s.key = k.key and s.state = 'alive' offset 0
             ) as s
             order by s.key",
        )
        .bind(keys)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)
    }

    // The interned ids of the owner's alive scopes, in key order: one range of `scopes_owned`.
    pub async fn find_alive_owned_ids(
        &mut self,
        owner: &AccountId,
    ) -> Result<Vec<i64>, StoreFault> {
        sqlx::query_scalar(
            "select id from sync.scopes where owner = $1 and state = 'alive' order by key",
        )
        .bind(owner.as_str())
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)
    }
}

impl ScopeRepository for PgScopes<'_> {
    async fn find(&mut self, keys: &[ScopeKey]) -> Result<Vec<ScopeHead>, StoreFault> {
        let keys: Vec<&str> = keys.iter().map(ScopeKey::as_str).collect();

        let rows = sqlx::query(
            "select key, kind::text as kind, owner, governor_scope, governor_type, seq,
                    counters::text, encode(digest, 'hex') as digest, open, clock_ms,
                    state::text as state, dead_at
             from sync.scopes
             where key = any($1::text[])
             order by key",
        )
        .bind(keys)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(|row| ScopeColumns::decode(self.registry, row)).collect()
    }

    async fn lock(&mut self, locks: &ScopeLocks) -> Result<Vec<HeldScope>, StoreFault> {
        let mut columns = ScopeColumns::new(self.registry);
        let mut modes = Vec::new();
        for (key, lock) in locks.locks() {
            columns.push(key, lock.created());

            let mode = match lock.mode() {
                LockMode::KeyShare => "key share",
                LockMode::Share => "share",
                LockMode::NoKeyUpdate => "no key update",
                LockMode::Update => "update",
            };
            modes.push(mode);
        }

        let pass = sqlx::query(
            "select key, kind::text as kind, owner, governor_scope, governor_type, seq,
                    counters::text, encode(digest, 'hex') as digest, open, clock_ms,
                    state::text as state, dead_at, inserted
             from (
               select (held.head).*, held.inserted
               from sync.lock_scopes($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
                    as held
             ) as locked
             order by key collate \"C\"",
        );
        let rows = columns
            .bind(pass)
            .bind(modes)
            .fetch_all(&mut *self.connection)
            .await
            .map_err(lock_fault)?;

        let mut held = Vec::new();
        for row in &rows {
            let head = ScopeColumns::decode(self.registry, row)?;
            let inserted: bool = row.try_get("inserted").map_err(store_fault)?;
            let Some(lock) = locks.locks().get(head.key()) else {
                unreachable!("a lock pass finds only the scopes it asks for");
            };
            held.push(HeldScope::new(head, lock.mode(), inserted));
        }

        Ok(held)
    }

    async fn lock_governed(&mut self, trees: &[Writable]) -> Result<Vec<ScopeHead>, StoreFault> {
        let trees: Vec<String> = trees
            .iter()
            .filter_map(|tree| match tree.scope().place() {
                ScopePlace::Tree(tree) => Some(tree.as_str().to_string()),
                ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => None,
            })
            .collect();

        let rows = sqlx::query(
            "select key, kind::text as kind, owner, governor_scope, governor_type, seq,
                    counters::text, encode(digest, 'hex') as digest, open, clock_ms,
                    state::text as state, dead_at
             from sync.scopes
             where kind = 'overlay' and tree = any($1::text[])
             order by key
             for update",
        )
        .bind(trees)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(|row| ScopeColumns::decode(self.registry, row)).collect()
    }

    async fn find_owned(&mut self, owner: &AccountId) -> Result<Vec<ScopeHead>, StoreFault> {
        let rows = sqlx::query(
            "select key, kind::text as kind, owner, governor_scope, governor_type, seq,
                    counters::text, encode(digest, 'hex') as digest, open, clock_ms,
                    state::text as state, dead_at
             from sync.scopes
             where owner = $1
             order by key",
        )
        .bind(owner.as_str())
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(|row| ScopeColumns::decode(self.registry, row)).collect()
    }

    // Two statements, so the overlays are found once the scope is held: none is created of a tree held so.
    async fn lock_with_overlays(&mut self, scope: &ScopeKey) -> Result<Vec<ScopeHead>, StoreFault> {
        let held = sqlx::query(
            "select key, kind::text as kind, owner, governor_scope, governor_type, seq,
                    counters::text, encode(digest, 'hex') as digest, open, clock_ms,
                    state::text as state, dead_at
             from sync.scopes
             where key = $1
             for update",
        )
        .bind(scope.as_str())
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(lock_fault)?;
        let Some(held) = held else {
            return Ok(Vec::new());
        };
        let head = ScopeColumns::decode(self.registry, &held)?;
        let ScopePlace::Tree(tree) = scope.place() else {
            return Ok(vec![head]);
        };

        let overlays = sqlx::query(
            "select key, kind::text as kind, owner, governor_scope, governor_type, seq,
                    counters::text, encode(digest, 'hex') as digest, open, clock_ms,
                    state::text as state, dead_at
             from sync.scopes
             where kind = 'overlay' and tree = $1
             order by key
             for update",
        )
        .bind(tree.as_str())
        .fetch_all(&mut *self.connection)
        .await
        .map_err(lock_fault)?;

        let mut held = vec![head];
        for overlay in &overlays {
            held.push(ScopeColumns::decode(self.registry, overlay)?);
        }
        Ok(held)
    }

    async fn find_dead_before(
        &mut self,
        after: Option<&Dated<ScopeKey>>,
        before: EpochMs,
        limit: usize,
    ) -> Result<Vec<Dated<ScopeKey>>, StoreFault> {
        let rows = sqlx::query(
            "select key, dead_at from sync.scopes
             where state = 'dead' and (dead_at, key) > ($1, $2) and dead_at < $3
             order by dead_at, key
             limit $4",
        )
        .bind(after.map_or(-1, |after| after.since().get().cast_signed()))
        .bind(after.map_or("", |after| after.key().as_str()))
        .bind(before.get().cast_signed())
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let mut found = Vec::new();
        for row in &rows {
            let dead_at: i64 = row.try_get("dead_at").map_err(store_fault)?;
            let key: String = row.try_get("key").map_err(store_fault)?;

            let dead_at = Column::new("sync.scopes.dead_at").epoch_ms(dead_at)?;
            let key = Column::new("sync.scopes.key").scope_key(&key)?;
            found.push(Dated::new(dead_at, key));
        }
        Ok(found)
    }
}

// A head a tool reads, or why it is none any more, under the interned id its rows name.
#[derive(Debug)]
pub struct SlicedHead {
    id: i64,
    key: String,
    head: Result<ScopeHead, StoreFault>,
}

impl SlicedHead {
    pub fn new(registry: &Registry, row: &PgRow) -> Result<Self, StoreFault> {
        let head = ScopeColumns::decode(registry, row).and_then(|head| {
            ScopeColumns::check_named(registry, row, &head)?;
            Ok(head)
        });

        Ok(Self {
            id: row.try_get("id").map_err(store_fault)?,
            key: row.try_get("key").map_err(store_fault)?,
            head,
        })
    }

    pub fn id(&self) -> i64 {
        self.id
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn head(&self) -> Result<&ScopeHead, &StoreFault> {
        self.head.as_ref()
    }

    pub fn into_head(self) -> Result<ScopeHead, StoreFault> {
        self.head
    }
}

// Heads as `sync.scopes`' columns, one array each for an `unnest`, and read back from them.
pub struct ScopeColumns<'h> {
    registry: &'h Registry,
    keys: Vec<&'h str>,
    kinds: Vec<Option<&'static str>>,
    owners: Vec<Option<&'h str>>,
    trees: Vec<Option<String>>,
    governor_scopes: Vec<Option<&'h str>>,
    governor_types: Vec<Option<&'h str>>,
    states: Vec<Option<&'static str>>,
    seqs: Vec<Option<i64>>,
    counters: Vec<Option<String>>,
    digests: Vec<Option<String>>,
    opens: Vec<Option<bool>>,
    clocks: Vec<Option<i64>>,
    dead_ats: Vec<Option<i64>>,
}

impl<'h> ScopeColumns<'h> {
    pub fn new(registry: &'h Registry) -> Self {
        Self {
            registry,
            keys: Vec::new(),
            kinds: Vec::new(),
            owners: Vec::new(),
            trees: Vec::new(),
            governor_scopes: Vec::new(),
            governor_types: Vec::new(),
            states: Vec::new(),
            seqs: Vec::new(),
            counters: Vec::new(),
            digests: Vec::new(),
            opens: Vec::new(),
            clocks: Vec::new(),
            dead_ats: Vec::new(),
        }
    }

    // A key with no head holds nulls: a lock pass locks it, inserting nothing.
    pub fn push(&mut self, key: &'h ScopeKey, head: Option<&'h ScopeHead>) {
        self.keys.push(key.as_str());

        let Some(head) = head else {
            self.kinds.push(None);
            self.owners.push(None);
            self.trees.push(None);
            self.governor_scopes.push(None);
            self.governor_types.push(None);
            self.states.push(None);
            self.seqs.push(None);
            self.counters.push(None);
            self.digests.push(None);
            self.opens.push(None);
            self.clocks.push(None);
            self.dead_ats.push(None);
            return;
        };

        let place = key.place();
        self.kinds.push(Some(place.kind_name()));
        self.owners.push(Some(head.owner().as_str()));
        self.trees.push(place.tree().map(|tree| tree.as_str().into()));

        let governor_type = head
            .governor()
            .map(|governor| self.registry.type_decl_by_id(governor.key().type_id()).name());
        self.governor_scopes.push(head.governor().map(|governor| governor.scope().as_str()));
        self.governor_types.push(governor_type);

        let counters = head.counters().iter().map(|(type_id, count)| {
            let type_name = self.registry.type_decl_by_id(*type_id).name();
            (Box::from(type_name), Json::Number(Number::count(*count)))
        });
        let counters: BTreeMap<Box<str>, Json> = counters.collect();
        let counters = Canonical::new(&Json::Object(Object::new(counters)));

        let dead_at = match head.state() {
            ScopeState::Alive => None,
            ScopeState::Dead { at } | ScopeState::Purged { at } => Some(at.get().cast_signed()),
        };
        self.states.push(Some(head.state().name()));
        self.seqs.push(Some(head.seq().get().cast_signed()));
        self.counters.push(Some(counters.as_str().into()));
        self.digests.push(Some(head.digest().to_string()));
        self.opens.push(Some(head.open()));
        self.clocks.push(Some(head.clock_ms().cast_signed()));
        self.dead_ats.push(dead_at);
    }

    // The thirteen arrays in the column order of `sync.scopes`, from the query's first parameter.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query
            .bind(self.keys)
            .bind(self.kinds)
            .bind(self.owners)
            .bind(self.trees)
            .bind(self.governor_scopes)
            .bind(self.governor_types)
            .bind(self.states)
            .bind(self.seqs)
            .bind(self.counters)
            .bind(self.digests)
            .bind(self.opens)
            .bind(self.clocks)
            .bind(self.dead_ats)
    }

    // The columns `decode` passes over hold what decides them: its key names a head's tree and the owner of a
    // product's or an overlay's scope, and a tree's governor is the product scope of its stored owner that the
    // registry's governor lives in.
    pub fn check_named(
        registry: &Registry,
        row: &PgRow,
        head: &ScopeHead,
    ) -> Result<(), StoreFault> {
        let place = head.key().place();
        let named = match &place {
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => head.clone(),
            ScopePlace::Tree(tree) => {
                Self::governed_tree(registry, tree.clone(), head.owner().clone())
                    .map_err(|error| Column::new("sync.scopes.key").id_error(error))?
            }
        };
        let [governor_scope_by, governor_type_by] = match &place {
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => [NamedBy::Key, NamedBy::Key],
            ScopePlace::Tree(_) => [NamedBy::Owner(head.owner().clone()), NamedBy::Registry],
        };

        let mut columns = ScopeColumns::new(registry);
        columns.push(named.key(), Some(&named));
        let named = [
            (
                "owner",
                "sync.scopes.owner",
                columns.owners[0],
                NamedBy::Key,
            ),
            (
                "tree",
                "sync.scopes.tree",
                columns.trees[0].as_deref(),
                NamedBy::Key,
            ),
            (
                "governor_scope",
                "sync.scopes.governor_scope",
                columns.governor_scopes[0],
                governor_scope_by,
            ),
            (
                "governor_type",
                "sync.scopes.governor_type",
                columns.governor_types[0],
                governor_type_by,
            ),
        ];
        for (name, column, named, by) in named {
            let stored: Option<String> = row.try_get(name).map_err(store_fault)?;
            if stored.as_deref() != named {
                return Err(Column::new(column).unnamed(stored.as_deref(), named, by).into());
            }
        }
        Ok(())
    }

    // The head of this owner's tree: the record that bears the tree's id governs it, in the product scope the
    // registry's governor lives in.
    pub fn governed_tree(
        registry: &Registry,
        tree: TreeId,
        owner: AccountId,
    ) -> Result<ScopeHead, IdError> {
        let Some(governor) = registry.governor() else {
            unreachable!("a registry without a governor serves no tree");
        };
        let Some(product) = registry.type_decl_by_id(governor).scope().product() else {
            unreachable!("a governor lives in a product's scope");
        };

        let governing_scope = ScopeKey::named(&ScopePlace::Product {
            account: owner.clone(),
            product: registry.product(product).name().clone(),
        });
        ScopeHead::tree(tree, owner, governing_scope, governor)
    }

    // A stored head of the kind its key names, its clock as the server stamp it keeps. A tree's governor is the
    // one stored, which the constraints keep beside the kind `tree` alone.
    pub fn decode(registry: &Registry, row: &PgRow) -> Result<ScopeHead, StoreFault> {
        let key: String = row.try_get("key").map_err(store_fault)?;
        let kind: String = row.try_get("kind").map_err(store_fault)?;
        let owner: String = row.try_get("owner").map_err(store_fault)?;
        let governor_scope: Option<String> = row.try_get("governor_scope").map_err(store_fault)?;
        let governor_type: Option<String> = row.try_get("governor_type").map_err(store_fault)?;
        let seq: i64 = row.try_get("seq").map_err(store_fault)?;
        let counters: String = row.try_get("counters").map_err(store_fault)?;
        let digest: String = row.try_get("digest").map_err(store_fault)?;
        let open: bool = row.try_get("open").map_err(store_fault)?;
        let clock_ms: i64 = row.try_get("clock_ms").map_err(store_fault)?;
        let state: String = row.try_get("state").map_err(store_fault)?;
        let dead_at: Option<i64> = row.try_get("dead_at").map_err(store_fault)?;

        let key = Column::new("sync.scopes.key").scope_key(&key)?;
        let place = key.place();
        if kind != place.kind_name() {
            let kind_column = Column::new("sync.scopes.kind");
            return Err(kind_column
                .unnamed(Some(&kind), Some(place.kind_name()), NamedBy::Key)
                .into());
        }

        let head = match place {
            ScopePlace::Product { account, product } => ScopeHead::product(account, product),
            ScopePlace::Overlay { account, tree } => ScopeHead::overlay(account, tree),
            ScopePlace::Tree(tree) => {
                let Some(governor_scope) = governor_scope else {
                    unreachable!("sync.scopes keeps the governing scope of every tree");
                };
                let Some(governor_type) = governor_type else {
                    unreachable!("sync.scopes keeps the governing type of every tree");
                };

                let owner = Column::new("sync.scopes.owner").account(&owner)?;
                let governing_scope =
                    Column::new("sync.scopes.governor_scope").scope_key(&governor_scope)?;
                let governor =
                    Column::new("sync.scopes.governor_type").type_id(registry, &governor_type)?;
                ScopeHead::tree(tree, owner, governing_scope, governor)
                    .map_err(|error| Column::new("sync.scopes.key").id_error(error))?
            }
        };

        let seq = Column::new("sync.scopes.seq").seq(seq)?;
        let digest = Column::new("sync.scopes.digest").digest(&digest)?;
        let mut head = head.with_seq(seq).with_digest(digest).with_open(open);

        let counters_column = Column::new("sync.scopes.counters");
        let counters = counters_column.json(&counters)?;
        let Some(counters) = counters.as_object() else {
            return Err(counters_column.unexpected(counters.kind().into(), "an object").into());
        };
        for (type_name, count) in counters.members() {
            let type_id = counters_column.type_id(registry, type_name)?;
            let Some(count) = count.as_number().and_then(Number::safe_count) else {
                return Err(counters_column.unexpected(count.kind().into(), "a count").into());
            };
            head = head.with_counter(type_id, count);
        }

        let clock_ms = Column::new("sync.scopes.clock_ms").count(clock_ms)?;
        let Ok(stamp) = Stamp::new(clock_ms, 0, Actor::SERVER) else {
            unreachable!("a safe count is a stamp's ms");
        };
        let Some(stamp) = ServerStamp::new(stamp) else {
            unreachable!("a stamp of the server's actor is a server stamp");
        };
        let head = head.with_server_stamp(&stamp);

        let dead_at = dead_at.map(|at| Column::new("sync.scopes.dead_at").epoch_ms(at));
        match (state.as_str(), dead_at.transpose()?) {
            ("alive", None) => Ok(head.with_state(ScopeState::Alive)),
            ("dead", Some(at)) => Ok(head.with_state(ScopeState::Dead { at })),
            ("purged", Some(at)) => Ok(head.with_state(ScopeState::Purged { at })),
            (state, dead_at) => {
                unreachable!("sync.scopes keeps no {state} scope that died at {dead_at:?}")
            }
        }
    }
}
