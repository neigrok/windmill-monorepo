use std::future::Future;
use std::sync::Arc;

use sync_core::clock::ServerClock;
use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_memory::errors::StateError;
use sync_memory::state::{KeptSection, ProductSection, ServerState};
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_postgres::store::{PgRead, PgStore, PgWrite};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::postgres::PgProbeTables;
use sync_probe::tables::ProbeTables;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Batch, ReadTransaction, Store, WriteTransaction};

// A product section as a PostgreSQL store keeps it: seeded in a write, read back from a snapshot.
pub trait PgSection: ProductSection {
    fn seed(&self, write: &mut PgWrite) -> impl Future<Output = Result<(), StoreFault>> + Send;

    fn dumped(&self, read: &mut PgRead) -> impl Future<Output = Result<Self, StoreFault>> + Send;
}

// A product whose tables are not built here keeps its section beside the store, as written.
impl PgSection for KeptSection {
    async fn seed(&self, _write: &mut PgWrite) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn dumped(&self, _read: &mut PgRead) -> Result<Self, StoreFault> {
        Ok(self.clone())
    }
}

impl PgSection for MemoryProbeTables {
    async fn seed(&self, write: &mut PgWrite) -> Result<(), StoreFault> {
        write.write(&self.writes()).await
    }

    async fn dumped(&self, read: &mut PgRead) -> Result<Self, StoreFault> {
        let writes = PgProbeTables::new(read.connection()).find_all().await?;

        let mut tables = Self::default();
        tables.apply(&writes);
        Ok(tables)
    }
}

// A server state in a PostgreSQL store, its JSON read by the memory codec, its clock kept beside.
pub struct PgServerState<'s, P> {
    registry: Arc<Registry>,
    store: &'s PgStore,
    clock: ServerClock,
    product: P,
}

impl<'s, P: PgSection> PgServerState<'s, P> {
    // A store that holds its state already, beside the clock of the engine over it.
    pub fn new(
        registry: Arc<Registry>,
        store: &'s PgStore,
        clock: ServerClock,
        product: P,
    ) -> Self {
        Self {
            registry,
            store,
            clock,
            product,
        }
    }

    // The state's tables written into an empty store in one transaction, as one batch.
    pub async fn seeded(
        state: &Json,
        registry: Arc<Registry>,
        store: &'s PgStore,
    ) -> Result<Self, StateError> {
        let seeded = ServerState::<P>::seeded(state, Arc::clone(&registry))?;
        let tables = seeded.store().snapshot()?;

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
        let mut write = store.write().await?;
        write.meta().insert(tables.meta().epoch()).await?;
        write.accounts().put(&accounts).await?;
        tables.product().seed(&mut write).await?;
        write.commit(batch).await?;

        let product = tables.product().clone();
        Ok(Self::new(registry, store, *seeded.clock(), product))
    }

    // The state's clock, which an engine over the store starts from.
    pub fn clock(&self) -> &ServerClock {
        &self.clock
    }

    // The state seeded into an empty store and dumped back.
    pub async fn round_trip(
        state: &Json,
        registry: Arc<Registry>,
        store: &'s PgStore,
    ) -> Result<Canonical, StateError> {
        let seeded = Self::seeded(state, registry, store).await?;
        seeded.dump().await
    }

    // The store's snapshot read into the memory codec's tables, written as a state.
    pub async fn dump(&self) -> Result<Canonical, StateError> {
        let mut read = self.store.read().await?;
        let epoch = read.find_epoch().await?;
        let accounts = read.find_all_accounts().await?;
        let product = self.product.dumped(&mut read).await?;
        let batch = read.find_all().await?;

        let mut account_table = AccountTable::default();
        for account in accounts {
            account_table.insert(account);
        }
        let mut tables = Tables::new(epoch, account_table, product);
        tables.apply(&batch);

        let store = MemoryStore::new(tables);
        let state = ServerState::new(Arc::clone(&self.registry), store, self.clock);
        state.dump()
    }
}
