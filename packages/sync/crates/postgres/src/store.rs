use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, PgConnection, PgPool, Postgres, Row as _, Transaction};
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordId, ReplicaId, ScopeKey, TypeId};
use sync_core::limits::{ByteCount, LOCK_TIMEOUT, STATEMENT_TIMEOUT};
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::ClockFloor;
use sync_server::ports::store::{
    Account, Batch, BootPosition, Epoch, Feed, FeedMark, FeedPage, MetaRepository, ReadTransaction,
    Removals, ScopeHead, ScopeRepository, Store, Tally, WriteTransaction,
};

use crate::accounts::PgAccounts;
use crate::claims::PgClaims;
use crate::errors::store_fault;
use crate::meta::PgMeta;
use crate::replicas::PgReplicas;
use crate::requests::PgRequests;
use crate::results::PgResults;
use crate::revisions::PgRevisions;
use crate::rows::PgRows;
use crate::scopes::PgScopes;

// The engine's store over a product service's PostgreSQL database and its registry.
pub struct PgStore {
    pool: PgPool,
    registry: Arc<Registry>,
}

impl PgStore {
    // A pool that never pings before use: a connection the server ended faults as transient.
    pub fn new(connect: PgConnectOptions, pool: PgPoolOptions, registry: Arc<Registry>) -> Self {
        let pool = pool.test_before_acquire(false).connect_lazy_with(connect);
        Self { pool, registry }
    }

    // The store of another registry over this one's pool.
    pub fn with_registry(&self, registry: Arc<Registry>) -> Self {
        Self {
            pool: self.pool.clone(),
            registry,
        }
    }

    // The store's pool, on which a product service runs its migrations.
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}

impl Store for PgStore {
    type Write = PgWrite;
    type Read = PgRead;

    fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    // A write locks under read committed. It waits for one holder at most LOCK_TIMEOUT, and for one after
    // another at most STATEMENT_TIMEOUT, and shares the store with the services: all in its BEGIN's query.
    async fn write(&self) -> Result<PgWrite, StoreFault> {
        let lock_timeout = LOCK_TIMEOUT.as_millis();
        let statement_timeout = STATEMENT_TIMEOUT.as_millis();
        let share = PgClaims::SHARE_FOR_WRITE;
        let begin = format!(
            "begin isolation level read committed; set local lock_timeout = {lock_timeout};
             set local statement_timeout = {statement_timeout}; {share}"
        );

        let transaction = self.pool.begin_with(AssertSqlSafe(begin)).await.map_err(store_fault)?;
        Ok(PgWrite::new(transaction, Arc::clone(&self.registry)))
    }

    // A read sees one snapshot for all its statements, each bounded by STATEMENT_TIMEOUT too.
    async fn read(&self) -> Result<PgRead, StoreFault> {
        let statement_timeout = STATEMENT_TIMEOUT.as_millis();
        let begin = format!(
            "begin isolation level repeatable read read only;
             set local statement_timeout = {statement_timeout}"
        );

        let transaction = self.pool.begin_with(AssertSqlSafe(begin)).await.map_err(store_fault)?;
        Ok(PgRead::new(transaction, Arc::clone(&self.registry)))
    }
}

// A write transaction: each repository works its own table, the batch commits them in one go.
pub struct PgWrite {
    transaction: Transaction<'static, Postgres>,
    registry: Arc<Registry>,
}

impl PgWrite {
    pub fn new(transaction: Transaction<'static, Postgres>, registry: Arc<Registry>) -> Self {
        Self {
            transaction,
            registry,
        }
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    // The transaction's connection, on which a product's storage writes its own tables.
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.transaction
    }

    pub fn accounts(&mut self) -> PgAccounts<'_> {
        PgAccounts::new(&mut self.transaction)
    }
}

impl WriteTransaction for PgWrite {
    type Meta<'t> = PgMeta<'t>;
    type Scopes<'t> = PgScopes<'t>;
    type Rows<'t> = PgRows<'t>;
    type Revisions<'t> = PgRevisions<'t>;
    type Replicas<'t> = PgReplicas<'t>;
    type Results<'t> = PgResults<'t>;
    type Requests<'t> = PgRequests<'t>;

    fn meta(&mut self) -> PgMeta<'_> {
        PgMeta::new(&mut self.transaction)
    }

    fn scopes(&mut self) -> PgScopes<'_> {
        PgScopes::new(&mut self.transaction, &self.registry)
    }

    fn rows(&mut self) -> PgRows<'_> {
        PgRows::new(&mut self.transaction, &self.registry)
    }

    fn revisions(&mut self) -> PgRevisions<'_> {
        PgRevisions::new(&mut self.transaction, &self.registry)
    }

    fn replicas(&mut self) -> PgReplicas<'_> {
        PgReplicas::new(&mut self.transaction)
    }

    fn results(&mut self) -> PgResults<'_> {
        PgResults::new(&mut self.transaction)
    }

    fn requests(&mut self) -> PgRequests<'_> {
        PgRequests::new(&mut self.transaction)
    }

    // The advisory lock is the transaction's, so it ends with the deletes it guards, however that comes:
    // a session that died gives it up with its work undone, and one gone silent is ended by the server.
    async fn claim_sweep(&mut self, timeout: Duration) -> Result<bool, StoreFault> {
        let claim = sqlx::query(
            "select pg_try_advisory_xact_lock(hashtext('sweep'), hashtext('sync')) as claimed,
                    set_config('idle_in_transaction_session_timeout', $1, true),
                    set_config('statement_timeout', $1, true)",
        )
        .bind(timeout.as_millis().to_string())
        .fetch_one(&mut *self.transaction)
        .await
        .map_err(store_fault)?;

        claim.try_get("claimed").map_err(store_fault)
    }

    async fn count_removals(&mut self, batch: &Batch) -> Result<Removals, StoreFault> {
        let mut removals = Removals::new(batch);

        let replicas = batch.replicas().iter().filter(|(_, write)| write.is_delete());
        let replicas: Vec<&ReplicaId> = replicas.map(|(id, _)| id).collect();
        if !replicas.is_empty() {
            removals = removals.with_results(self.results().count(&replicas).await?);
        }

        if !batch.purges().is_empty() {
            let purged = self.scopes().find_ids(batch.purges()).await?;
            removals = removals
                .with_rows(self.rows().count(&purged).await?)
                .with_revisions(self.revisions().count(&purged).await?);
        }

        Ok(removals)
    }

    // A purge first, then one statement per table the batch touches, scopes first for the rows.
    async fn apply(&mut self, batch: Batch) -> Result<(), StoreFault> {
        if !batch.purges().is_empty() {
            let purged = self.scopes().find_ids(batch.purges()).await?;
            self.revisions().purge(&purged).await?;
            self.rows().purge(&purged).await?;
        }

        self.scopes().write(&batch).await?;
        self.rows().write(&batch).await?;
        self.revisions().write(&batch).await?;
        self.replicas().write(&batch).await?;
        self.results().write(&batch).await?;
        self.requests().write(&batch).await
    }

    // A ROLLBACK that fails too has lost its session, which the server then ends undone: the batch's own
    // fault is what its caller learns.
    async fn commit(mut self, batch: Batch) -> Result<(), StoreFault> {
        if let Err(fault) = self.apply(batch).await {
            let _ = self.rollback().await;
            return Err(fault);
        }

        self.transaction.commit().await.map_err(store_fault)
    }

    // ROLLBACK sent and answered, so every row lock the write took is free when this returns.
    async fn rollback(self) -> Result<(), StoreFault> {
        self.transaction.rollback().await.map_err(store_fault)
    }
}

// A read transaction over one snapshot: it reads through the repositories and lends none.
pub struct PgRead {
    transaction: Transaction<'static, Postgres>,
    registry: Arc<Registry>,
}

impl PgRead {
    pub fn new(transaction: Transaction<'static, Postgres>, registry: Arc<Registry>) -> Self {
        Self {
            transaction,
            registry,
        }
    }

    // The snapshot's connection, on which a product's storage reads its own tables.
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.transaction
    }

    pub async fn find_all_accounts(&mut self) -> Result<Vec<Account>, StoreFault> {
        PgAccounts::new(&mut self.transaction).find_all().await
    }

    // Every head, row, revision, replica, result and request, as one batch a server state applies.
    pub async fn find_all(&mut self) -> Result<Batch, StoreFault> {
        let heads = PgScopes::new(&mut self.transaction, &self.registry).find_all().await?;
        let rows = PgRows::new(&mut self.transaction, &self.registry).find_all().await?;
        let revisions = PgRevisions::new(&mut self.transaction, &self.registry).find_all().await?;
        let replicas = PgReplicas::new(&mut self.transaction).find_all().await?;
        let results = PgResults::new(&mut self.transaction).find_all().await?;
        let requests = PgRequests::new(&mut self.transaction).find_all().await?;

        let mut batch = Batch::new();
        for head in heads {
            batch.put_scope(head);
        }
        for row in rows {
            batch.put_row(row);
        }
        for revision in revisions {
            batch.keep_revision(revision);
        }
        for replica in replicas {
            batch.put_replica(replica);
        }
        for result in results {
            batch.put_result(result);
        }
        for request in requests {
            batch.put_request(request);
        }
        Ok(batch)
    }
}

impl ReadTransaction for PgRead {
    async fn find_epoch(&mut self) -> Result<Epoch, StoreFault> {
        PgMeta::new(&mut self.transaction).find_epoch().await
    }

    async fn find_accounts(&mut self, ids: &[AccountId]) -> Result<Vec<Account>, StoreFault> {
        PgAccounts::new(&mut self.transaction).find(ids).await
    }

    async fn find_scopes(&mut self, keys: &[ScopeKey]) -> Result<Vec<ScopeHead>, StoreFault> {
        PgScopes::new(&mut self.transaction, &self.registry).find(keys).await
    }

    async fn find_clock_floor(&mut self) -> Result<ClockFloor, StoreFault> {
        PgScopes::new(&mut self.transaction, &self.registry).find_clock_floor().await
    }

    async fn read_boot_page(
        &mut self,
        scope: &ScopeKey,
        position: &BootPosition,
        budget: ByteCount,
    ) -> Result<FeedPage, StoreFault> {
        let through = Some(position.as_of());
        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.read_page(scope, position.after(), through, Feed::Boot, budget).await
    }

    async fn holds_visible(
        &mut self,
        scope: &ScopeKey,
        types: &[TypeId],
    ) -> Result<bool, StoreFault> {
        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.holds_visible(scope, types).await
    }

    async fn tally_visible(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> Result<Tally, StoreFault> {
        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.tally_visible(scope, type_id).await
    }

    async fn count_boot_rows(&mut self, scope: &ScopeKey, as_of: Seq) -> Result<u64, StoreFault> {
        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.count_boot(scope, as_of).await
    }

    async fn read_live_page(
        &mut self,
        scope: &ScopeKey,
        after: &FeedMark,
        budget: ByteCount,
    ) -> Result<FeedPage, StoreFault> {
        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.read_page(scope, Some(after), None, Feed::Live, budget).await
    }

    async fn find_rows(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> Result<Vec<Row>, StoreFault> {
        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.find_rows(scope, type_id, None).await
    }

    async fn find_rows_by_ids(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
        ids: &[RecordId],
    ) -> Result<Vec<Row>, StoreFault> {
        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.find_rows(scope, type_id, Some(ids)).await
    }
}
