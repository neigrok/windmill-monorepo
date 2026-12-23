use std::collections::{BTreeMap, BTreeSet};
use std::ops::DerefMut;
use std::sync::Arc;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, PgConnection, PgPool, Postgres, Row as _, Transaction};
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::digest::AccountMark;
use sync_core::id::{AccountId, RecordId, ReplicaId, ScopeKey, TypeId};
use sync_core::limits::{ByteCount, LOCK_TIMEOUT, STATEMENT_TIMEOUT, SWEEP_TIMEOUT};
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_server::errors::{OpenError, StoreFault};
use sync_server::ports::clock::ClockFloor;
use sync_server::ports::store::{
    Account, AccountRepository, AccountState, Batch, BootPosition, Epoch, Feed, FeedMark, FeedPage,
    Footprint, OwnedRows, OwnerWideRef, ReadTransaction, Removals, RowAddress, ScopeHead,
    ScopeRepository, Store, Tally, WriteTransaction,
};

use crate::account_fences::PgAccountFences;
use crate::accounts::PgAccounts;
use crate::claims::PgClaims;
use crate::columns::Column;
use crate::erased_accounts::PgErasedAccounts;
use crate::errors::{open_error, store_fault};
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

    // The store's epoch drawn once it is migrated, and whether this drew it: a created store keeps its own.
    pub async fn create(&self) -> Result<bool, StoreFault> {
        let mut connection = self.pool.acquire().await.map_err(store_fault)?;
        PgMeta::new(&mut connection).create().await
    }
}

impl Store for PgStore {
    type ProductStorage = PgProductStorage;
    type Write = PgWrite;
    type Read = PgRead;

    fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    // BEGIN shares, proves the epoch, holds the account, then refuses an erasure or a fence in a snapshot after that lock.
    async fn write(&self, account: &AccountId, epoch: &Epoch) -> Result<PgWrite, OpenError> {
        let lock_timeout = LOCK_TIMEOUT.as_millis();
        let statement_timeout = STATEMENT_TIMEOUT.as_millis();
        let share = PgClaims::SHARE_FOR_WRITE;
        // Hex reads the same whatever `standard_conforming_strings` says.
        let held_epoch = epoch.hex();
        let mark = AccountMark::new(account);
        let account_key = mark.lock_key();
        let account_mark = mark.to_string();
        let begin = format!(
            "begin isolation level read committed; set local lock_timeout = {lock_timeout};
             set local statement_timeout = {statement_timeout}; {share};
             select sync.refuse_other_epoch(convert_from(decode('{held_epoch}', 'hex'), 'UTF8'));
             select pg_advisory_xact_lock({account_key});
             select sync.refuse_closed(decode('{account_mark}', 'hex'))"
        );

        let began = self.pool.begin_with(AssertSqlSafe(begin)).await;
        let transaction = began.map_err(|error| open_error(error, epoch))?;
        Ok(PgWrite::new(transaction, Arc::clone(&self.registry)))
    }

    // Locks like an account's write and shares the store; each statement and each idle gap may take SWEEP_TIMEOUT.
    async fn maintain(&self) -> Result<PgWrite, StoreFault> {
        let lock_timeout = LOCK_TIMEOUT.as_millis();
        let sweep_timeout = SWEEP_TIMEOUT.as_millis();
        let share = PgClaims::SHARE_FOR_WRITE;
        let begin = format!(
            "begin isolation level read committed; set local lock_timeout = {lock_timeout};
             set local statement_timeout = {sweep_timeout};
             set local idle_in_transaction_session_timeout = {sweep_timeout}; {share}"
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

// A write transaction: each repository works its own table on the product storage's connection; the batch commits all.
pub struct PgWrite {
    storage: PgProductStorage,
    registry: Arc<Registry>,
}

impl PgWrite {
    pub(crate) fn new(
        transaction: Transaction<'static, Postgres>,
        registry: Arc<Registry>,
    ) -> Self {
        Self {
            storage: PgProductStorage::new(transaction),
            registry,
        }
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    // The store's one meta row, which only a tool or an import writes: an engine holds the epoch it read.
    pub fn meta(&mut self) -> PgMeta<'_> {
        PgMeta::new(self.storage.connection())
    }

    // The transaction's connection, on which a tool or an import runs beside the repositories.
    pub fn connection(&mut self) -> &mut PgConnection {
        self.storage.connection()
    }

    pub fn erased_accounts(&mut self) -> PgErasedAccounts<'_> {
        PgErasedAccounts::new(self.storage.connection())
    }

    // The write's own view, uncommitted rows included; under an import's exclusive claim nothing else commits.
    pub fn read_own(&mut self) -> PgRead<&mut PgConnection> {
        PgRead::new(self.storage.connection(), Arc::clone(&self.registry))
    }
}

impl WriteTransaction for PgWrite {
    type ProductStorage = PgProductStorage;
    type Accounts<'t> = PgAccounts<'t>;
    type Scopes<'t> = PgScopes<'t>;
    type Rows<'t> = PgRows<'t>;
    type Revisions<'t> = PgRevisions<'t>;
    type Replicas<'t> = PgReplicas<'t>;
    type Results<'t> = PgResults<'t>;
    type Requests<'t> = PgRequests<'t>;
    type Fences<'t> = PgAccountFences<'t>;

    fn accounts(&mut self) -> PgAccounts<'_> {
        PgAccounts::new(self.storage.connection())
    }

    fn scopes(&mut self) -> PgScopes<'_> {
        PgScopes::new(self.storage.connection(), &self.registry)
    }

    fn rows(&mut self) -> PgRows<'_> {
        PgRows::new(self.storage.connection(), &self.registry)
    }

    fn revisions(&mut self) -> PgRevisions<'_> {
        PgRevisions::new(self.storage.connection(), &self.registry)
    }

    fn replicas(&mut self) -> PgReplicas<'_> {
        PgReplicas::new(self.storage.connection())
    }

    fn results(&mut self) -> PgResults<'_> {
        PgResults::new(self.storage.connection())
    }

    fn requests(&mut self) -> PgRequests<'_> {
        PgRequests::new(self.storage.connection())
    }

    fn fences(&mut self) -> PgAccountFences<'_> {
        PgAccountFences::new(self.storage.connection())
    }

    async fn find_account_state(
        &mut self,
        account: &AccountId,
    ) -> Result<AccountState, StoreFault> {
        self.read_own().find_account_state(account).await
    }

    async fn find_footprint(&mut self, account: &AccountId) -> Result<Footprint, StoreFault> {
        self.read_own().find_footprint(account).await
    }

    fn product_storage(&mut self) -> &mut PgProductStorage {
        &mut self.storage
    }

    // A transaction's lock, ending with the deletes it guards: a dead session drops it, a silent one is ended.
    async fn claim_sweep(&mut self) -> Result<bool, StoreFault> {
        sqlx::query_scalar("select pg_try_advisory_xact_lock(hashtext('sweep'), hashtext('sync'))")
            .fetch_one(self.storage.connection())
            .await
            .map_err(store_fault)
    }

    async fn count_removals(&mut self, batch: &Batch) -> Result<Removals, StoreFault> {
        let mut removals = Removals::new(batch);

        let replicas = batch.replicas().iter().filter(|(_, write)| write.is_delete());
        let replicas: Vec<&ReplicaId> = replicas.map(|(id, _)| id).collect();
        if !replicas.is_empty() {
            removals = removals.with_results(self.results().count(&replicas).await?);
        }

        if !batch.purges().is_empty() {
            let purged: BTreeSet<ScopeKey> = batch.purges().keys().cloned().collect();
            let purged = self.scopes().find_ids(&purged).await?;
            removals = removals
                .with_rows(self.rows().count(&purged).await?)
                .with_revisions(self.revisions().count(&purged).await?);
        }

        Ok(removals)
    }

    // A purge first, then one statement per touched table: scopes before their rows, and dying heads after their rows.
    async fn apply(&mut self, batch: Batch) -> Result<(), StoreFault> {
        batch.check_registry(&self.registry)?;

        if !batch.purges().is_empty() {
            let purged: BTreeSet<ScopeKey> = batch.purges().keys().cloned().collect();
            let purged = self.scopes().find_ids(&purged).await?;
            self.revisions().purge(&purged).await?;
            self.rows().purge(&purged).await?;
        }

        self.accounts().write(&batch).await?;
        self.erased_accounts().write(&batch).await?;
        self.fences().write(&batch).await?;
        self.scopes().write(&batch).await?;
        self.scopes().delete_erased(&batch).await?;
        self.rows().write(&batch).await?;
        self.revisions().write(&batch).await?;
        self.replicas().write(&batch).await?;
        self.results().write(&batch).await?;
        self.requests().write(&batch).await
    }

    // A failed ROLLBACK has lost its session, which the server ends undone, so the caller learns the batch's own fault.
    async fn commit(mut self, batch: Batch) -> Result<(), StoreFault> {
        if let Err(fault) = self.apply(batch).await {
            let _ = self.rollback().await;
            return Err(fault);
        }

        self.storage.commit().await
    }

    // ROLLBACK sent and answered, so every row lock the write took is free when this returns.
    async fn rollback(self) -> Result<(), StoreFault> {
        self.storage.rollback().await
    }
}

// The admitting transaction lent to a product, so its tables commit with the admission; the engine's write ends it.
pub struct PgProductStorage {
    transaction: Transaction<'static, Postgres>,
}

impl PgProductStorage {
    pub(crate) fn new(transaction: Transaction<'static, Postgres>) -> Self {
        Self { transaction }
    }

    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.transaction
    }

    pub(crate) async fn commit(self) -> Result<(), StoreFault> {
        self.transaction.commit().await.map_err(store_fault)
    }

    pub(crate) async fn rollback(self) -> Result<(), StoreFault> {
        self.transaction.rollback().await.map_err(store_fault)
    }
}

// What a product's table runs its statements on: the admitting transaction, a snapshot, or a connection of its own.
pub trait PgHandle: Send {
    fn connection(&mut self) -> &mut PgConnection;
}

impl PgHandle for PgProductStorage {
    fn connection(&mut self) -> &mut PgConnection {
        PgProductStorage::connection(self)
    }
}

impl<C: DerefMut<Target = PgConnection> + Send> PgHandle for PgRead<C> {
    fn connection(&mut self) -> &mut PgConnection {
        PgRead::connection(self)
    }
}

impl PgHandle for PgConnection {
    fn connection(&mut self) -> &mut PgConnection {
        self
    }
}

// Two `compile_fail` doctests pin that a product builds no engine repository or engine write on what it is lent.
#[cfg(doctest)]
#[doc = include_str!("constructor_bounds.md")]
pub struct ConstructorBounds;

// One snapshot read through the repositories, lending none: the store's own, or a write's connection for a tool.
pub struct PgRead<C = Transaction<'static, Postgres>> {
    transaction: C,
    registry: Arc<Registry>,
}

impl<C: DerefMut<Target = PgConnection> + Send> PgRead<C> {
    pub(crate) fn new(transaction: C, registry: Arc<Registry>) -> Self {
        Self {
            transaction,
            registry,
        }
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    pub fn scopes(&mut self) -> PgScopes<'_> {
        PgScopes::new(&mut self.transaction, &self.registry)
    }

    // The snapshot's connection, on which a product's storage reads its own tables.
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.transaction
    }

    pub async fn find_all_accounts(&mut self) -> Result<Vec<Account>, StoreFault> {
        PgAccounts::new(&mut self.transaction).find_all().await
    }

    // Each account whose writes do not open, by its mark, as `sync.account_state` tells a write's BEGIN.
    pub async fn find_closed_accounts(
        &mut self,
    ) -> Result<BTreeMap<AccountMark, AccountState>, StoreFault> {
        let rows = sqlx::query(
            "select mark, state from (
               select mark, sync.account_state(mark) as state
               from (select mark from sync.erased_accounts union select mark from sync.account_fences) as kept
             ) as closed
             where state <> 'open'",
        )
        .fetch_all(&mut *self.transaction)
        .await
        .map_err(store_fault)?;

        let mut closed = BTreeMap::new();
        for row in &rows {
            let mark: Vec<u8> = row.try_get("mark").map_err(store_fault)?;
            let state: String = row.try_get("state").map_err(store_fault)?;

            let mark = Column::new("sync.account_fences.mark").account_mark(&mark)?;
            let state = Column::new("sync.account_state").account_state(&state)?;
            closed.insert(mark, state);
        }
        Ok(closed)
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

impl<C: DerefMut<Target = PgConnection> + Send> ReadTransaction for PgRead<C> {
    async fn find_epoch(&mut self) -> Result<Epoch, StoreFault> {
        PgMeta::new(&mut self.transaction).find_epoch().await
    }

    async fn find_accounts(&mut self, ids: &[AccountId]) -> Result<Vec<Account>, StoreFault> {
        PgAccounts::new(&mut self.transaction).find(ids).await
    }

    // One statement through `sync.account_state`, which a write's BEGIN refuses by too.
    async fn find_account_state(
        &mut self,
        account: &AccountId,
    ) -> Result<AccountState, StoreFault> {
        let mark = AccountMark::new(account);

        let state: String = sqlx::query_scalar("select sync.account_state($1)")
            .bind(mark.bytes().as_slice())
            .fetch_one(&mut *self.transaction)
            .await
            .map_err(store_fault)?;

        Ok(Column::new("sync.account_state").account_state(&state)?)
    }

    async fn find_scopes(&mut self, keys: &[ScopeKey]) -> Result<Vec<ScopeHead>, StoreFault> {
        PgScopes::new(&mut self.transaction, &self.registry).find(keys).await
    }

    async fn find_footprint(&mut self, account: &AccountId) -> Result<Footprint, StoreFault> {
        let holds_scopes =
            PgScopes::new(&mut self.transaction, &self.registry).holds_owned(account).await?;
        let holds_replicas = PgReplicas::new(&mut self.transaction).holds_owned(account).await?;
        let holds_requests = PgRequests::new(&mut self.transaction).holds_owned(account).await?;
        Ok(Footprint::new(holds_scopes, holds_replicas, holds_requests))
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
        types: &[&TypeDecl],
    ) -> Result<bool, StoreFault> {
        types
            .iter()
            .try_for_each(|declared| self.registry.check_declared(declared))
            .map_err(StoreFault::foreign_read)?;

        let type_ids: Vec<TypeId> = types.iter().map(|declared| declared.id()).collect();
        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.holds_visible(scope, &type_ids).await
    }

    async fn tally_visible(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
    ) -> Result<Tally, StoreFault> {
        self.registry.check_declared(type_decl).map_err(StoreFault::foreign_read)?;

        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.tally_visible(scope, type_decl.id()).await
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
        type_decl: &TypeDecl,
    ) -> Result<Vec<Row>, StoreFault> {
        self.registry.check_declared(type_decl).map_err(StoreFault::foreign_read)?;

        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.find_rows(scope, type_decl.id(), None).await
    }

    async fn find_rows_by_ids(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
        ids: &[RecordId],
    ) -> Result<Vec<Row>, StoreFault> {
        self.registry.check_declared(type_decl).map_err(StoreFault::foreign_read)?;

        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.find_rows(scope, type_decl.id(), Some(ids)).await
    }

    async fn find_owned_rows(
        &mut self,
        owner: &AccountId,
        types: &[&TypeDecl],
    ) -> Result<OwnedRows, StoreFault> {
        types
            .iter()
            .try_for_each(|declared| self.registry.check_declared(declared))
            .map_err(StoreFault::foreign_read)?;

        let mut scopes = PgScopes::new(&mut self.transaction, &self.registry);
        let scope_ids = scopes.find_alive_owned_ids(owner).await?;

        let type_ids: Vec<TypeId> = types.iter().map(|declared| declared.id()).collect();
        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.find_in_scopes(&scope_ids, &type_ids).await
    }

    async fn find_rows_in_scopes(
        &mut self,
        scopes: &[ScopeKey],
        types: &[&TypeDecl],
    ) -> Result<OwnedRows, StoreFault> {
        types
            .iter()
            .try_for_each(|declared| self.registry.check_declared(declared))
            .map_err(StoreFault::foreign_read)?;

        let mut heads = PgScopes::new(&mut self.transaction, &self.registry);
        let scope_ids = heads.find_alive_ids(scopes).await?;

        let type_ids: Vec<TypeId> = types.iter().map(|declared| declared.id()).collect();
        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.find_in_scopes(&scope_ids, &type_ids).await
    }

    async fn find_owned_by_ref(
        &mut self,
        owner: &AccountId,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> Result<BTreeMap<RowAddress, Row>, StoreFault> {
        let owner_wide = OwnerWideRef::new(&self.registry, field)?;

        let mut rows = PgRows::new(&mut self.transaction, &self.registry);
        rows.find_owned_by_ref(owner, &owner_wide, ids).await
    }
}

#[cfg(test)]
mod tests {
    use sqlx::Executor;

    use super::*;
    use crate::test_database::{wait_for_lock_waiters, with_store};

    // The proof reads a snapshot taken once the store's lock is held, so it meets the epoch the rotation drew.
    #[tokio::test(flavor = "current_thread")]
    #[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
    async fn a_write_that_waited_for_a_rotation_is_refused_by_the_epoch_it_drew() {
        with_store("rotated_waiter", async |store, pool| {
            pool.execute("insert into sync.meta (epoch) values ('ep-1')").await.unwrap();
            let john = AccountId::new("John Doe").unwrap();
            let held = Epoch::new("ep-1").unwrap();

            let mut rotation = pool.begin().await.unwrap();
            assert!(PgClaims::new(&mut rotation).take_for_transaction().await.unwrap());

            let waiting = store.write(&john, &held);
            let rotating = async {
                wait_for_lock_waiters(&pool, 1).await;
                let rotated = PgMeta::new(&mut rotation).rotate(&held).await.unwrap().unwrap();
                rotation.commit().await.unwrap();
                rotated
            };
            let (waited, rotated) = tokio::join!(waiting, rotating);

            let refused = match waited {
                Ok(_) => "opens".to_string(),
                Err(OpenError::Erased) => "refused as erased".to_string(),
                Err(error @ (OpenError::Fenced | OpenError::Store(_))) => error.to_string(),
            };

            let opened = store.write(&john, &rotated).await.unwrap();
            opened.rollback().await.unwrap();

            assert_eq!(
                refused,
                format!(
                    "transient epoch change (the engine serves under epoch ep-1, the store holds {})",
                    rotated.as_str()
                )
            );
        })
        .await;
    }
}
