use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::Arc;

use sqlx::AssertSqlSafe;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_core::clock::ServerClock;
use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeKey;
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{KeptSection, ProductSection, ServerState};
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_postgres::errors::{MigrateError, store_fault};
use sync_postgres::migrate::migrate;
use sync_postgres::store::{PgProductStorage, PgRead, PgStore, PgWrite};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::postgres::{MIGRATOR, PgProbeTables};
use sync_probe::tables::ProbeTables;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Batch, ReadTransaction, Store, WriteTransaction};

use crate::errors::CorpusError;
use crate::relay::Relay;
use crate::stores::CorpusStore;

// A product section as a PostgreSQL store keeps it: seeded in a write's product storage, read back from a snapshot.
pub trait PgSection: ProductSection {
    fn seed(
        &self,
        storage: &mut PgProductStorage,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    fn read(read: &mut PgRead) -> impl Future<Output = Result<Self, StoreFault>> + Send;
}

// A product whose tables are not built here has none to keep its section in.
impl PgSection for KeptSection {
    async fn seed(&self, _storage: &mut PgProductStorage) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn read(_read: &mut PgRead) -> Result<Self, StoreFault> {
        Ok(Self::default())
    }
}

impl PgSection for MemoryProbeTables {
    async fn seed(&self, storage: &mut PgProductStorage) -> Result<(), StoreFault> {
        storage.write(&self.writes()).await
    }

    async fn read(read: &mut PgRead) -> Result<Self, StoreFault> {
        let writes = PgProbeTables::new(read.connection()).find_all().await?;

        let mut tables = Self::default();
        tables.apply(&writes);
        Ok(tables)
    }
}

// One database, emptied for each state: the engine passes a relay, seeding and reading back do not.
pub struct InPostgres {
    direct: PgStore,
    served: PgStore,
    relay: Relay,
    // Statements over every table at once: none has to go first, and a new one is not overlooked.
    empty: String,
    contents: String,
}

impl InPostgres {
    // Every table but the migrations', with its columns no server state names: those the database numbers
    // or dates by itself, when a replica was last seen, and a scope's clock floor, which keeps server stamps
    // its rows may no longer hold.
    const TABLES: &str = "select c.oid::regclass::text,
            array(select a.attname::text from pg_attribute a
                  left join pg_attrdef d on d.adrelid = a.attrelid and d.adnum = a.attnum
                  where a.attrelid = c.oid and a.attnum > 0
                    and (a.attidentity <> '' or pg_get_expr(d.adbin, d.adrelid) = 'now()'
                         or (c.relname = 'replicas' and a.attname = 'last_seen')
                         or (c.relname = 'scopes' and a.attname = 'clock_ms')))
         from pg_class c
         where c.relkind = 'r' and c.relname <> 'migrations'
           and c.relnamespace in ('sync'::regnamespace, 'probe'::regnamespace)";

    // Over the database `options` names, which it migrates.
    pub async fn new(
        options: &PgConnectOptions,
        registry: Arc<Registry>,
    ) -> Result<Self, MigrateError> {
        let one_connection = PgPoolOptions::new().max_connections(1);
        let direct = PgStore::new(
            options.clone(),
            one_connection.clone(),
            Arc::clone(&registry),
        );
        migrate(direct.pool()).await?;
        MIGRATOR.run(direct.pool()).await?;

        let tables: Vec<(String, Vec<String>)> =
            sqlx::query_as(Self::TABLES).fetch_all(direct.pool()).await?;
        let mut deletes = Vec::new();
        let mut reads = Vec::new();
        for (at, (table, own_columns)) in tables.iter().enumerate() {
            let own_columns = own_columns.join(",");
            deletes.push(format!("t{at} as (delete from {table})"));
            reads.push(format!(
                "select '{table} ' || (jsonb_set(to_jsonb(t), '{{scope_id}}', coalesce(
                   (select to_jsonb(s.key) from sync.scopes s
                    where s.id = (to_jsonb(t) ->> 'scope_id')::bigint), 'null'), false)
                 - '{{{own_columns}}}'::text[])::text
                 from {table} t"
            ));
        }

        let relay = Relay::new(options).await?;
        let served = PgStore::new(relay.options().clone(), one_connection, registry);
        Ok(Self {
            direct,
            served,
            relay,
            empty: format!("with {} select", deletes.join(", ")),
            contents: format!(
                "select count(*) || ' of ' || line from ({}) lines (line) group by line",
                reads.join(" union all ")
            ),
        })
    }

    // Where a test breaks a statement of an engine over a store it seeded.
    pub fn relay(&self) -> &Relay {
        &self.relay
    }

    // Its connections ended, before the database goes.
    pub async fn close(&self) {
        self.served.pool().close().await;
        self.direct.pool().close().await;
    }

    // Every row of every table as text, its scope named by key, and how many are alike.
    async fn contents(&self) -> Result<BTreeSet<String>, StoreFault> {
        let contents = sqlx::query_scalar(AssertSqlSafe(self.contents.as_str()));
        let rows: Vec<String> =
            contents.fetch_all(self.direct.pool()).await.map_err(store_fault)?;
        Ok(rows.into_iter().collect())
    }

    // The tables written whole into an empty store, as one batch in one commit.
    pub async fn fill<P: PgSection>(
        mut write: PgWrite,
        tables: &Tables<P>,
    ) -> Result<(), StoreFault> {
        let mut batch = Batch::new();
        for head in tables.scopes().all() {
            batch.put_scope(head.clone());
        }
        for scope in tables.rows().scope_keys() {
            let writes = tables.rows().scope(scope).into_iter().flat_map(|rows| rows.all());
            for write in writes {
                batch.put_row(write.clone());
            }
        }
        for revision in tables.revisions().all() {
            batch.keep_revision(revision.clone());
        }
        for replica in tables.replicas().all() {
            batch.put_replica(replica.clone());
        }
        for result in tables.results().all() {
            batch.put_result(result.clone());
        }
        for request in tables.requests().all() {
            batch.put_request(request.clone());
        }

        let accounts: Vec<_> = tables.accounts().all().cloned().collect();
        write.meta().insert(tables.meta().epoch()).await?;
        write.accounts().put(&accounts).await?;
        tables.product().seed(write.product_storage()).await?;
        write.commit(batch).await
    }

    // Every table a store holds at one snapshot.
    pub async fn read<P: PgSection>(store: &PgStore) -> Result<Tables<P>, StoreFault> {
        let mut read = store.read().await?;
        let epoch = read.find_epoch().await?;
        let accounts = read.find_all_accounts().await?;
        let product = P::read(&mut read).await?;
        let batch = read.find_all().await?;

        let mut account_table = AccountTable::default();
        for account in accounts {
            account_table.insert(account);
        }
        let mut tables = Tables::new(epoch, account_table, product);
        tables.apply(&batch);
        Ok(tables)
    }
}

impl<P: PgSection> CorpusStore<P> for InPostgres {
    type Store = PgStore;

    async fn seed(&self, state: ServerState<P>) -> Result<PgStore, StoreFault> {
        let registry = Arc::clone(state.store().registry());
        let tables = state.store().snapshot()?;

        let mut write = self.direct.with_registry(Arc::clone(&registry)).maintain().await?;
        let empty = sqlx::query(AssertSqlSafe(self.empty.as_str()));
        empty.execute(write.connection()).await.map_err(store_fault)?;
        Self::fill(write, &tables).await?;

        Ok(self.served.with_registry(registry))
    }

    // The dump is seeded again, and a column of the database that comes out otherwise is an error. A scope's
    // clock floor only has a bound there: the server stamps its rows hold.
    async fn state(
        &self,
        store: &PgStore,
        clock: ServerClock,
    ) -> Result<ServerState<P>, StateError> {
        let registry = store.registry();
        let left = self.contents().await?;
        let tables = Self::read(&self.direct.with_registry(Arc::clone(registry))).await?;
        let left_floors: BTreeMap<ScopeKey, u64> =
            tables.scopes().all().map(|head| (head.key().clone(), head.clock_ms())).collect();
        let state = ServerState::new(MemoryStore::new(Arc::clone(registry), tables), clock);

        let again = ServerState::<P>::seeded(&state.to_json()?, Arc::clone(registry))?;
        for head in again.store().snapshot()?.scopes().all() {
            let floor = left_floors.get(head.key()).copied().unwrap_or_default();
            if floor < head.clock_ms() {
                let reason = format!(
                    "scope {} keeps clock floor {floor}, below the server stamp {} its rows hold",
                    head.key(),
                    head.clock_ms()
                );
                return Err(StateError::new(
                    "tables",
                    StateFault::Product(reason.into()),
                ));
            }
        }
        self.seed(again).await?;
        let seeded = self.contents().await?;
        if left != seeded {
            let left_alone: Vec<_> = left.difference(&seeded).collect();
            let seeded_alone: Vec<_> = seeded.difference(&left).collect();
            let reason = format!("left {left_alone:?}, which its dump seeds as {seeded_alone:?}");
            return Err(StateError::new(
                "tables",
                StateFault::Product(reason.into()),
            ));
        }

        Ok(state)
    }

    async fn read_state(
        &self,
        store: &PgStore,
        clock: ServerClock,
    ) -> Result<ServerState<P>, StateError> {
        let registry = store.registry();
        let tables = Self::read(&self.direct.with_registry(Arc::clone(registry))).await?;
        Ok(ServerState::new(
            MemoryStore::new(Arc::clone(registry), tables),
            clock,
        ))
    }

    async fn take_statements(&self) -> Result<usize, CorpusError> {
        let sent = self.relay.take_once_idle(self.served.pool()).await?;
        Ok(sent.statements())
    }
}
