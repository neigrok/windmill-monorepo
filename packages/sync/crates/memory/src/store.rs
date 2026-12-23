use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, ready};
use std::ops;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{AccountId, RecordId, RecordKey, ScopeKey, ScopePlace, TypeId};
use sync_core::limits::ByteCount;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_server::errors::{AdapterReport, FaultCause, OpenError, StoreFault, TransientCause};
use sync_server::ports::clock::ClockFloor;
use sync_server::ports::store::{
    Account, AccountState, Batch, BootPosition, Epoch, Feed, FeedMark, FeedPage, Footprint,
    OwnedRows, OwnerWideRef, ReadTransaction, Removals, RowAddress, ScopeHead, Store, Tally,
    WriteTransaction,
};

use crate::tables::{
    AccountFenceTable, AccountTable, EarlyWrites, MemoryReplicas, MemoryRows, MemoryScopes,
    RequestTable, ResultTable, RevisionTable, Tables,
};

// Every future over the memory store and its credentials is ready when first polled.
pub fn finished<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    match pin!(future).poll(&mut context) {
        Poll::Ready(output) => output,
        Poll::Pending => unreachable!("a memory future is ready when first polled"),
    }
}

// Three `compile_fail` doctests pin that no code outside the crate begins a transaction over tables it holds.
#[cfg(doctest)]
#[doc = include_str!("constructor_bounds.md")]
pub struct ConstructorBounds;

// The store in memory: snapshot reads, and the first of two overlapping commits wins.
pub struct MemoryStore<P> {
    registry: Arc<Registry>,
    committed: Arc<CommittedTables<P>>,
}

impl<P: Clone + Send + Sync + 'static> MemoryStore<P> {
    // Tables holding a row of another registry than the store's are refused, as PostgreSQL never reads one.
    pub fn new(registry: Arc<Registry>, tables: Tables<P>) -> Result<Self, StoreFault> {
        tables.rows().all().try_for_each(|write| write.stored_row().check_registry(&registry))?;

        Ok(Self {
            registry,
            committed: Arc::new(CommittedTables::new(tables)),
        })
    }

    pub fn snapshot(&self) -> Result<Tables<P>, StoreFault> {
        self.committed.snapshot()
    }
}

impl<P: Clone + Send + Sync + 'static> Store for MemoryStore<P> {
    type ProductStorage = MemoryProductStorage<P>;
    type Write = MemoryWrite<P>;
    type Read = MemoryRead<P>;

    fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    // Refused on a snapshot holding another epoch, the account's mark or its fence; one begun before either loses at commit.
    fn write(
        &self,
        account: &AccountId,
        epoch: &Epoch,
    ) -> impl Future<Output = Result<Self::Write, OpenError>> + Send {
        let registry = Arc::clone(&self.registry);
        let committed = Arc::clone(&self.committed);
        let began = match self.snapshot() {
            Ok(tables) if tables.meta().epoch() != epoch => {
                let changed = TransientCause::EpochChanged {
                    held: epoch.clone(),
                    stored: tables.meta().epoch().clone(),
                };
                Err(OpenError::Store(StoreFault::Transient(changed)))
            }
            Ok(tables) => match tables.account_state(account) {
                AccountState::Open => Ok(MemoryWrite::new(registry, committed, tables)),
                AccountState::Fenced => Err(OpenError::Fenced),
                AccountState::Erased => Err(OpenError::Erased),
            },
            Err(fault) => Err(OpenError::Store(fault)),
        };
        ready(began)
    }

    fn maintain(&self) -> impl Future<Output = Result<Self::Write, StoreFault>> + Send {
        let registry = Arc::clone(&self.registry);
        let committed = Arc::clone(&self.committed);
        let began = self.snapshot().map(|tables| MemoryWrite::new(registry, committed, tables));
        ready(began)
    }

    fn read(&self) -> impl Future<Output = Result<Self::Read, StoreFault>> + Send {
        let registry = Arc::clone(&self.registry);
        let began = self.snapshot().map(|tables| MemoryRead::new(registry, tables));
        ready(began)
    }
}

// The tables as last committed, shared by the store and every write transaction it began.
pub struct CommittedTables<P> {
    tables: Mutex<Tables<P>>,
}

impl<P: Clone + Send + Sync + 'static> CommittedTables<P> {
    pub const ADAPTER: &str = "memory";

    pub(crate) fn new(tables: Tables<P>) -> Self {
        Self {
            tables: Mutex::new(tables),
        }
    }

    pub fn snapshot(&self) -> Result<Tables<P>, StoreFault> {
        let tables = self.locked()?;
        Ok(tables.clone())
    }

    // The tables under the mutex, which a commit that panicked leaves poisoned: a fault.
    fn locked(&self) -> Result<MutexGuard<'_, Tables<P>>, StoreFault> {
        self.tables.lock().map_err(|_| {
            let report = AdapterReport::new(
                Self::ADAPTER,
                "a commit panicked and left the tables poisoned",
            );
            StoreFault::Fault(FaultCause::Adapter(report))
        })
    }

    // A transaction that wrote nothing commits as is; one that wrote loses to any later commit.
    pub fn commit(
        &self,
        began_at: u64,
        early: &EarlyWrites,
        batches: &[Batch],
        product: Option<Arc<P>>,
    ) -> Result<(), StoreFault> {
        if early.is_empty() && batches.iter().all(Batch::is_empty) && product.is_none() {
            return Ok(());
        }

        let mut tables = self.locked()?;
        if tables.commit() != began_at {
            let detail = format!(
                "a transaction begun at commit {began_at} met commit {}",
                tables.commit()
            );
            let report = AdapterReport::new(Self::ADAPTER, &detail);
            return Err(StoreFault::Transient(TransientCause::Serialization(report)));
        }

        tables.insert(early);
        for batch in batches {
            tables.apply(batch);
        }
        if let Some(product) = product {
            tables.replace_product(product);
        }
        tables.advance();
        Ok(())
    }
}

// A write transaction over its snapshot, its early writes and the product's storage; its batches wait for the commit.
pub struct MemoryWrite<P> {
    registry: Arc<Registry>,
    committed: Arc<CommittedTables<P>>,
    tables: Tables<P>,
    early: EarlyWrites,
    applied: Vec<Batch>,
    storage: MemoryProductStorage<P>,
}

impl<P: Clone + Send + Sync + 'static> MemoryWrite<P> {
    pub(crate) fn new(
        registry: Arc<Registry>,
        committed: Arc<CommittedTables<P>>,
        tables: Tables<P>,
    ) -> Self {
        let storage = MemoryProductStorage::new(Arc::clone(tables.shared_product()));
        Self {
            registry,
            committed,
            tables,
            early: EarlyWrites::default(),
            applied: Vec::new(),
            storage,
        }
    }
}

impl<P: Clone + Send + Sync + 'static> WriteTransaction for MemoryWrite<P> {
    type ProductStorage = MemoryProductStorage<P>;
    type Accounts<'t>
        = &'t AccountTable
    where
        Self: 't;
    type Scopes<'t>
        = MemoryScopes<'t>
    where
        Self: 't;
    type Rows<'t>
        = MemoryRows<'t>
    where
        Self: 't;
    type Revisions<'t>
        = &'t RevisionTable
    where
        Self: 't;
    type Replicas<'t>
        = MemoryReplicas<'t>
    where
        Self: 't;
    type Results<'t>
        = &'t ResultTable
    where
        Self: 't;
    type Requests<'t>
        = &'t RequestTable
    where
        Self: 't;
    type Fences<'t>
        = &'t AccountFenceTable
    where
        Self: 't;

    fn accounts(&mut self) -> Self::Accounts<'_> {
        self.tables.accounts()
    }

    fn scopes(&mut self) -> Self::Scopes<'_> {
        MemoryScopes::new(self.tables.scopes(), &mut self.early)
    }

    fn rows(&mut self) -> Self::Rows<'_> {
        let scopes = MemoryScopes::new(self.tables.scopes(), &mut self.early);
        MemoryRows::new(scopes, self.tables.rows())
    }

    fn revisions(&mut self) -> Self::Revisions<'_> {
        self.tables.revisions()
    }

    fn replicas(&mut self) -> Self::Replicas<'_> {
        MemoryReplicas::new(self.tables.replicas(), &mut self.early)
    }

    fn results(&mut self) -> Self::Results<'_> {
        self.tables.results()
    }

    fn requests(&mut self) -> Self::Requests<'_> {
        self.tables.requests()
    }

    fn fences(&mut self) -> Self::Fences<'_> {
        self.tables.account_fences()
    }

    // The snapshot's: any commit after it makes this transaction lose once it wrote.
    fn find_account_state(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<AccountState, StoreFault>> + Send {
        ready(Ok(self.tables.account_state(account)))
    }

    // The snapshot's, with the scopes and replicas this transaction wrote early.
    fn find_footprint(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Footprint, StoreFault>> + Send {
        let holds_scopes =
            self.tables.scopes().holds_owned(account) || self.early.scopes().holds_owned(account);
        let bound = self.early.replicas().values().any(|replica| replica.account() == account);
        let holds_replicas = bound || self.tables.replicas().holds_owned(account);
        let holds_requests = self.tables.requests().holds_owned(account);

        ready(Ok(Footprint::new(
            holds_scopes,
            holds_replicas,
            holds_requests,
        )))
    }

    fn product_storage(&mut self) -> &mut MemoryProductStorage<P> {
        &mut self.storage
    }

    // Two sweeps that overlap meet at commit, where the first of any two writers wins.
    fn claim_sweep(&mut self) -> impl Future<Output = Result<bool, StoreFault>> + Send {
        ready(Ok(true))
    }

    fn count_removals(
        &mut self,
        batch: &Batch,
    ) -> impl Future<Output = Result<Removals, StoreFault>> + Send {
        ready(Ok(self.tables.count_removals(batch)))
    }

    fn apply(&mut self, batch: Batch) -> impl Future<Output = Result<(), StoreFault>> + Send {
        if let Err(fault) = batch.check_registry(&self.registry) {
            return ready(Err(fault));
        }

        self.applied.push(batch);
        ready(Ok(()))
    }

    // The snapshot goes before the batches apply, so no table is copied for this transaction.
    fn commit(self, batch: Batch) -> impl Future<Output = Result<(), StoreFault>> + Send {
        if let Err(fault) = batch.check_registry(&self.registry) {
            return ready(Err(fault));
        }

        let began_at = self.tables.commit();
        let Self {
            registry: _,
            committed,
            tables,
            early,
            mut applied,
            storage,
        } = self;
        drop(tables);

        applied.push(batch);
        let product = storage.into_written();
        ready(committed.commit(began_at, &early, &applied, product))
    }

    // A snapshot holds no lock: its transaction ends undone as it goes.
    fn rollback(self) -> impl Future<Output = Result<(), StoreFault>> + Send {
        ready(Ok(()))
    }
}

// The product's table in a memory write, as the transaction sees it: the commit installs it whole once written.
pub struct MemoryProductStorage<P> {
    product: Arc<P>,
    written: bool,
}

impl<P: Clone> MemoryProductStorage<P> {
    pub(crate) fn new(product: Arc<P>) -> Self {
        Self {
            product,
            written: false,
        }
    }

    // The product's table, its own writes included.
    pub fn product(&self) -> &P {
        &self.product
    }

    // The product's table for a write, copied first while a snapshot or the store still shares it.
    pub fn product_mut(&mut self) -> &mut P {
        self.written = true;
        Arc::make_mut(&mut self.product)
    }

    // The table the commit installs, none where nothing was written.
    pub(crate) fn into_written(self) -> Option<Arc<P>> {
        self.written.then_some(self.product)
    }
}

// A read transaction over the snapshot it began on.
pub struct MemoryRead<P> {
    registry: Arc<Registry>,
    tables: Tables<P>,
}

impl<P: Clone + Send + Sync + 'static> MemoryRead<P> {
    // Only the store reads its own tables, which it checked when it was made and checks on every write.
    pub(crate) fn new(registry: Arc<Registry>, tables: Tables<P>) -> Self {
        Self { registry, tables }
    }

    pub fn tables(&self) -> &Tables<P> {
        &self.tables
    }

    pub fn product(&self) -> &P {
        self.tables.product()
    }
}

impl<P: Clone + Send + Sync + 'static> ReadTransaction for MemoryRead<P> {
    fn find_epoch(&mut self) -> impl Future<Output = Result<Epoch, StoreFault>> + Send {
        ready(Ok(self.tables.meta().epoch().clone()))
    }

    fn find_accounts(
        &mut self,
        ids: &[AccountId],
    ) -> impl Future<Output = Result<Vec<Account>, StoreFault>> + Send {
        ready(Ok(self.tables.accounts().find(ids)))
    }

    fn find_account_state(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<AccountState, StoreFault>> + Send {
        ready(Ok(self.tables.account_state(account)))
    }

    fn find_scopes(
        &mut self,
        keys: &[ScopeKey],
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send {
        ready(Ok(self.tables.scopes().find(keys)))
    }

    fn find_footprint(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Footprint, StoreFault>> + Send {
        ready(Ok(self.tables.footprint(account)))
    }

    fn find_clock_floor(&mut self) -> impl Future<Output = Result<ClockFloor, StoreFault>> + Send {
        ready(Ok(self.tables.scopes().clock_floor()))
    }

    fn read_boot_page(
        &mut self,
        scope: &ScopeKey,
        position: &BootPosition,
        budget: ByteCount,
    ) -> impl Future<Output = Result<FeedPage, StoreFault>> + Send {
        let through = ops::Bound::Included(position.as_of());
        let page = self.tables.rows().page(scope, position.after(), through, Feed::Boot, budget);

        ready(Ok(page))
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
        Ok(self.tables.rows().holds_visible(scope, &type_ids))
    }

    async fn tally_visible(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
    ) -> Result<Tally, StoreFault> {
        self.registry.check_declared(type_decl).map_err(StoreFault::foreign_read)?;

        Ok(self.tables.rows().tally_visible(scope, type_decl.id()))
    }

    fn count_boot_rows(
        &mut self,
        scope: &ScopeKey,
        as_of: Seq,
    ) -> impl Future<Output = Result<u64, StoreFault>> + Send {
        ready(Ok(self.tables.rows().count_boot(scope, as_of)))
    }

    fn read_live_page(
        &mut self,
        scope: &ScopeKey,
        after: &FeedMark,
        budget: ByteCount,
    ) -> impl Future<Output = Result<FeedPage, StoreFault>> + Send {
        let through = ops::Bound::Unbounded;
        let page = self.tables.rows().page(scope, Some(after), through, Feed::Live, budget);

        ready(Ok(page))
    }

    async fn find_rows(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
    ) -> Result<Vec<Row>, StoreFault> {
        self.registry.check_declared(type_decl).map_err(StoreFault::foreign_read)?;

        let stored = self.tables.rows().find_by_type(scope, type_decl.id());
        let decoded: Vec<Option<Row>> =
            stored.iter().map(|row| row.row()).collect::<Result<_, _>>()?;
        Ok(decoded.into_iter().flatten().collect())
    }

    async fn find_rows_by_ids(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
        ids: &[RecordId],
    ) -> Result<Vec<Row>, StoreFault> {
        self.registry.check_declared(type_decl).map_err(StoreFault::foreign_read)?;

        let wanted: BTreeSet<&RecordId> = ids.iter().collect();
        let addresses = wanted
            .into_iter()
            .map(|id| RowAddress::new(scope.clone(), RecordKey::new(type_decl.id(), id.clone())));
        let stored = addresses.filter_map(|address| self.tables.rows().find(&address));
        let decoded: Vec<Option<Row>> = stored.map(|row| row.row()).collect::<Result<_, _>>()?;
        Ok(decoded.into_iter().flatten().collect())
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

        let wanted: BTreeSet<TypeId> = types.iter().map(|declared| declared.id()).collect();
        let tables = &self.tables;
        let owned = tables.scopes().find_owned(owner);

        let mut rows = OwnedRows::new();
        let added = owned
            .iter()
            .filter(|head| head.is_alive())
            .flat_map(|head| {
                wanted
                    .iter()
                    .flat_map(move |type_id| tables.rows().find_by_type(head.key(), *type_id))
            })
            .try_for_each(|stored| rows.add(&stored));

        added.map(|()| rows)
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

        let wanted: BTreeSet<TypeId> = types.iter().map(|declared| declared.id()).collect();
        let tables = &self.tables;
        let asked: BTreeSet<&ScopeKey> = scopes.iter().collect();

        let mut rows = OwnedRows::new();
        let added = asked
            .into_iter()
            .filter_map(|scope| tables.scopes().head(scope))
            .filter(|head| head.is_alive())
            .flat_map(|head| {
                wanted
                    .iter()
                    .flat_map(move |type_id| tables.rows().find_by_type(head.key(), *type_id))
            })
            .try_for_each(|stored| rows.add(&stored));

        added.map(|()| rows)
    }

    fn find_owned_by_ref(
        &mut self,
        owner: &AccountId,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, StoreFault>> + Send {
        let owner_wide = match OwnerWideRef::new(&self.registry, field) {
            Ok(owner_wide) => owner_wide,
            Err(fault) => return ready(Err(fault)),
        };
        let field = owner_wide.field();
        let scopes = self.tables.scopes();
        let rows = self.tables.rows();
        let own_overlays = scopes.find_owned(owner).into_iter().filter(|head| {
            let ScopePlace::Overlay { tree, .. } = head.key().place() else {
                return false;
            };
            let tree_owner = scopes.head(&ScopeKey::tree(&tree)).map(ScopeHead::owner);
            head.is_alive() && tree_owner == Some(owner)
        });

        let found = own_overlays
            .flat_map(|overlay| rows.find_by_ref(overlay.key(), field, ids))
            .filter_map(|stored| {
                let address = stored.address().clone();
                stored.row().transpose().map(|row| row.map(|row| (address, row)))
            })
            .collect();

        ready(found)
    }
}

#[cfg(test)]
mod tests {
    use std::slice;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    use sync_core::clock::EpochMs;
    use sync_core::digest::PayloadDigest;
    use sync_core::errors::ForeignDeclaration;
    use sync_core::id::{ProductName, ReplicaId, TreeId};
    use sync_core::jcs::Canonical;
    use sync_core::json::{Json, Object};
    use sync_core::seq::IntentNumber;
    use sync_server::access::Reader;
    use sync_server::errors::PositionError;
    use sync_server::ports::store::{
        HeldScope, LockMode, ReplicaRepository, ResultKey, ResultRepository, Revision, RevisionKey,
        RevisionRepository, RowRepository, RowWrite, ScopeLocks, ScopeRepository, StoredResult,
        TextField,
    };
    use sync_server::revisions::RevisionPrune;

    use super::*;
    use crate::state::{KeptSection, ServerState};
    use crate::tables::AccountTable;

    fn probe_registry() -> Arc<Registry> {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let document = Json::parse(document).unwrap();
        Arc::new(Registry::load(&document).unwrap())
    }

    fn empty_store() -> MemoryStore<KeptSection> {
        let tables = Tables::new(
            Epoch::new("ep-1").unwrap(),
            AccountTable::default(),
            KeptSection::default(),
        );
        MemoryStore::new(probe_registry(), tables).unwrap()
    }

    fn seeded(state: &[u8]) -> ServerState<KeptSection> {
        let state = Json::parse(state).unwrap();
        ServerState::seeded(&state, probe_registry()).unwrap()
    }

    fn probe_scope(account: &str) -> ScopeHead {
        let account = AccountId::new(account).unwrap();
        ScopeHead::product(account, ProductName::new("probe").unwrap())
    }

    #[test]
    fn a_transaction_reads_its_snapshot_and_of_two_overlapping_writers_only_the_first_commits() {
        let store = empty_store();
        let created = probe_scope("John Doe");
        let scope = created.key().clone();

        let abandoned = finished(store.maintain()).unwrap();
        drop(abandoned);

        let mut before = finished(store.read()).unwrap();
        let mut first = finished(store.maintain()).unwrap();
        let mut second = finished(store.maintain()).unwrap();

        let mut first_batch = Batch::new();
        first_batch.put_scope(created.clone().with_seq(Seq::new(1).unwrap()));
        let mut second_batch = Batch::new();
        second_batch.put_scope(created.with_seq(Seq::new(2).unwrap()));

        let first_sees = finished(first.scopes().find(slice::from_ref(&scope))).unwrap();
        let first_commit = finished(first.commit(first_batch));
        let second_sees = finished(second.scopes().find(slice::from_ref(&scope))).unwrap();
        let second_commit = finished(second.commit(second_batch));

        let before_sees = finished(before.find_scopes(slice::from_ref(&scope))).unwrap();
        let mut after = finished(store.read()).unwrap();
        let after_sees = finished(after.find_scopes(&[scope])).unwrap();
        let after_seqs: Vec<u64> = after_sees.iter().map(|head| head.seq().get()).collect();

        let lost = AdapterReport::new("memory", "a transaction begun at commit 0 met commit 1");
        assert_eq!(first_sees, []);
        assert_eq!(first_commit, Ok(()));
        assert_eq!(second_sees, []);
        assert_eq!(
            second_commit,
            Err(StoreFault::Transient(TransientCause::Serialization(lost)))
        );
        assert_eq!(before_sees, []);
        assert_eq!(after_seqs, [1]);
    }

    #[test]
    fn a_write_opened_under_another_epoch_than_the_store_holds_is_refused_naming_both() {
        let store = empty_store();
        let john = AccountId::new("John Doe").unwrap();

        let refused = finished(store.write(&john, &Epoch::new("ep-0").unwrap())).map(|_| "opens");
        let opened = finished(store.write(&john, &Epoch::new("ep-1").unwrap())).map(|_| "opens");

        let changed = TransientCause::EpochChanged {
            held: Epoch::new("ep-0").unwrap(),
            stored: Epoch::new("ep-1").unwrap(),
        };
        assert_eq!(
            refused,
            Err(OpenError::Store(StoreFault::Transient(changed)))
        );
        assert_eq!(opened, Ok("opens"));
    }

    #[test]
    fn a_transaction_that_writes_nothing_commits_without_moving_the_store_on() {
        let store = empty_store();
        let idle = finished(store.maintain()).unwrap();
        let writer = finished(store.maintain()).unwrap();

        let mut batch = Batch::new();
        batch.put_scope(probe_scope("John Doe"));

        let idle_commit = finished(idle.commit(Batch::new()));
        let writer_commit = finished(writer.commit(batch));

        assert_eq!(idle_commit, Ok(()));
        assert_eq!(writer_commit, Ok(()));
        assert_eq!(store.snapshot().unwrap().commit(), 1);
    }

    #[test]
    fn concurrent_writers_lose_no_update_and_readers_never_see_a_torn_commit() {
        let store = Arc::new(empty_store());
        let left = probe_scope("John Doe");
        let right = probe_scope("Jane Doe");
        let keys = [left.key().clone(), right.key().clone()];
        let commits = Arc::new(AtomicU64::new(0));

        let writers: Vec<thread::JoinHandle<()>> = (0..8)
            .map(|_| {
                let store = Arc::clone(&store);
                let left = left.clone();
                let right = right.clone();
                let keys = keys.clone();
                let commits = Arc::clone(&commits);
                thread::spawn(move || {
                    let mut done = 0;
                    let mut attempt = 0;
                    while done < 500 {
                        attempt += 1;
                        let mut write = finished(store.maintain()).unwrap();
                        let heads = finished(write.scopes().find(&keys)).unwrap();
                        let seq = heads.first().map_or(0, |head| head.seq().get());
                        assert!(heads.iter().all(|head| head.seq().get() == seq));

                        if attempt % 7 == 3 {
                            drop(write);
                            continue;
                        }
                        thread::yield_now();

                        let next = Seq::new(seq + 1).unwrap();
                        let mut batch = Batch::new();
                        batch.put_scope(left.clone().with_seq(next));
                        batch.put_scope(right.clone().with_seq(next));
                        match finished(write.commit(batch)) {
                            Ok(()) => {
                                done += 1;
                                commits.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(StoreFault::Transient(TransientCause::Serialization(_))) => {}
                            Err(other) => panic!("a commit faulted: {other}"),
                        }
                    }
                })
            })
            .collect();

        let readers: Vec<thread::JoinHandle<()>> = (0..4)
            .map(|_| {
                let store = Arc::clone(&store);
                let keys = keys.clone();
                thread::spawn(move || {
                    let mut last = 0;
                    for _ in 0..20_000 {
                        let mut read = finished(store.read()).unwrap();
                        let heads = finished(read.find_scopes(&keys)).unwrap();
                        let seqs: Vec<u64> = heads.iter().map(|head| head.seq().get()).collect();
                        let Some(seq) = seqs.first().copied() else {
                            continue;
                        };

                        assert_eq!(
                            seqs,
                            [seq, seq],
                            "a read saw one commit's scopes torn apart"
                        );
                        assert!(
                            seq >= last,
                            "a later snapshot went back to seq {seq} from {last}"
                        );
                        last = seq;
                    }
                })
            })
            .collect();

        for handle in writers.into_iter().chain(readers) {
            handle.join().unwrap();
        }

        let mut read = finished(store.read()).unwrap();
        let heads = finished(read.find_scopes(&keys)).unwrap();
        let seqs: Vec<u64> = heads.iter().map(|head| head.seq().get()).collect();
        assert_eq!(seqs, [4000, 4000]);
        assert_eq!(commits.load(Ordering::Relaxed), 4000);
    }

    #[test]
    fn two_pushes_binding_one_new_replica_neither_fault_nor_reset_its_last_n() {
        let store = empty_store();
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let account = AccountId::new("John Doe").unwrap();
        let seen_at = EpochMs::new(1_000).unwrap();

        let mut first = finished(store.maintain()).unwrap();
        let mut second = finished(store.maintain()).unwrap();
        let first_bound = finished(first.replicas().bind(&replica, &account, seen_at)).unwrap();
        let second_bound = finished(second.replicas().bind(&replica, &account, seen_at)).unwrap();

        let mut batch = Batch::new();
        batch.put_replica(first_bound.replica().clone().with_last_n(IntentNumber::new(1).unwrap()));
        let first_commit = finished(first.commit(batch));
        let second_commit = finished(second.commit(Batch::new()));

        let mut retry = finished(store.maintain()).unwrap();
        let retried = finished(retry.replicas().bind(&replica, &account, seen_at)).unwrap();

        let mut batch = Batch::new();
        batch.drop_replica(replica);
        finished(retry.commit(batch)).unwrap();
        let mut after_drop = finished(store.maintain()).unwrap();
        let rebound = finished(after_drop.replicas().bind(&replica, &account, seen_at)).unwrap();

        let lost = AdapterReport::new("memory", "a transaction begun at commit 0 met commit 1");
        assert!(first_bound.inserted());
        assert!(second_bound.inserted());
        assert_eq!(first_commit, Ok(()));
        assert_eq!(
            second_commit,
            Err(StoreFault::Transient(TransientCause::Serialization(lost)))
        );
        assert!(!retried.inserted());
        assert_eq!(retried.replica().last_n().get(), 1);
        assert!(rebound.inserted());
        assert_eq!(rebound.replica().last_n().get(), 0);
    }

    #[test]
    fn a_lock_pass_inserts_an_absent_scope_which_its_own_reads_see_and_its_commit_keeps() {
        let store = empty_store();
        let created = probe_scope("John Doe");
        let stored = probe_scope("Jane Doe").with_seq(Seq::new(4).unwrap());
        let keys = [created.key().clone(), stored.key().clone()];

        let mut batch = Batch::new();
        batch.put_scope(stored.clone());
        let write = finished(store.maintain()).unwrap();
        finished(write.commit(batch)).unwrap();

        let mut locks = ScopeLocks::new();
        for (head, mode) in [
            (&created, LockMode::NoKeyUpdate),
            (&stored, LockMode::Update),
        ] {
            let reader = Reader::new(Some(head.owner()));
            let scope = reader.writable(head.key(), None).unwrap();
            locks.create(&scope, mode);
        }
        let mut write = finished(store.maintain()).unwrap();
        let locked = finished(write.scopes().lock(&locks)).unwrap();
        let seen = finished(write.scopes().find(&keys)).unwrap();
        finished(write.commit(Batch::new())).unwrap();

        let mut read = finished(store.read()).unwrap();
        let committed = finished(read.find_scopes(&keys)).unwrap();

        let held = [
            HeldScope::new(stored.clone(), LockMode::Update, false),
            HeldScope::new(created.clone(), LockMode::NoKeyUpdate, true),
        ];
        let both = [stored, created];
        assert_eq!(locked, held);
        assert_eq!(seen, both);
        assert_eq!(committed, both);
    }

    #[test]
    fn a_restarted_clock_stamps_above_every_server_stamp_any_scope_stores() {
        let state = seeded(
            br#"{
                "epoch": "ep-1",
                "clock": {"ms": 10000, "counter": 0},
                "scopes": {
                    "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 2,
                        "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
                    "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1,
                        "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                        "governedBy": "acct:John Doe/probe#board#b_00000001"}
                },
                "rows": {"tree:b_00000001": [
                    {"t": "meta", "id": "meta", "f": {"visibility": ["public", "5000:3:srv"]}, "seq": 1, "rc": 1000, "ru": 5000}
                ]},
                "spent": {"acct:John Doe/probe": [
                    {"t": "card", "id": "card0002", "born": "1500:0:r_aaaaaaaaaaaa", "lifeStamp": "6000:0:srv", "seq": 2},
                    {"t": "card", "id": "card0003", "born": "1500:0:r_aaaaaaaaaaaa", "lifeStamp": "3000:0:srv", "seq": 1},
                    {"t": "card", "id": "card0004", "born": "1500:0:r_aaaaaaaaaaaa", "lifeStamp": "7000:0:r_aaaaaaaaaaaa", "seq": 2}
                ]}
            }"#,
        );

        let mut read = finished(state.store().read()).unwrap();
        let floor = finished(read.find_clock_floor()).unwrap();
        let mut clock = floor.clock().unwrap();
        let stamp = clock.tick(EpochMs::new(1000).unwrap()).unwrap();

        assert_eq!(floor, ClockFloor::new(6000));
        assert_eq!(stamp.stamp().to_string(), "6001:1:srv");
    }

    #[test]
    fn a_feed_page_runs_in_feed_order_after_its_mark_within_its_budget_and_a_boot_keeps_dead_rows_of_derived_types_only()
     {
        let state = seeded(
            br#"{
                "epoch": "ep-1",
                "clock": {"ms": 10000, "counter": 0},
                "scopes": {"tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 3,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}},
                "rows": {"tree:b_00000001": [
                    {"t": "link", "id": "oak", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "seq": 2, "rc": 1500, "ru": 2000},
                    {"t": "meta", "id": "meta", "f": {"title": ["Plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000},
                    {"t": "tag", "id": "ash", "life": ["alive", "1500:0:r_aaaaaaaaaaaa"], "born": "1500:0:r_aaaaaaaaaaaa",
                     "f": {"label": ["Ash", "1500:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1500, "ru": 1500},
                    {"t": "tag", "id": "elm", "life": ["dead", "2600:0:r_aaaaaaaaaaaa"], "born": "2100:0:r_aaaaaaaaaaaa",
                     "seq": 3, "rc": 2100, "ru": 2600}
                ]},
                "spent": {"tree:b_00000001": [
                    {"t": "tag", "id": "fir", "born": "2200:0:r_aaaaaaaaaaaa", "lifeStamp": "2700:0:r_aaaaaaaaaaaa", "seq": 3}
                ]}
            }"#,
        );
        let registry = state.store().registry();
        let tree = ScopeKey::parse("tree:b_00000001").unwrap();
        let link = registry.type_id("link").unwrap();
        let tag = registry.type_id("tag").unwrap();
        let oak = RecordKey::new(link, RecordId::new(&Json::String("oak".into())).unwrap());
        let fir = RecordKey::new(tag, RecordId::new(&Json::String("fir".into())).unwrap());

        let meta = r#"{"f":{"title":["Plan","1000:0:r_aaaaaaaaaaaa"]},"id":"meta","rc":1000,"ru":1000,"seq":1,"t":"meta"}"#;
        let ash = r#"{"born":"1500:0:r_aaaaaaaaaaaa","f":{"label":["Ash","1500:0:r_aaaaaaaaaaaa"]},"id":"ash","life":["alive","1500:0:r_aaaaaaaaaaaa"],"rc":1500,"ru":1500,"seq":2,"t":"tag"}"#;
        let elm = r#"{"born":"2100:0:r_aaaaaaaaaaaa","id":"elm","life":["dead","2600:0:r_aaaaaaaaaaaa"],"seq":3,"t":"tag"}"#;
        let fir_wire = r#"{"born":"2200:0:r_aaaaaaaaaaaa","id":"fir","life":["dead","2700:0:r_aaaaaaaaaaaa"],"seq":3,"t":"tag"}"#;
        let oak_wire = r#"{"id":"oak","life":["dead","2000:0:r_aaaaaaaaaaaa"],"seq":2,"t":"link"}"#;

        let mut read = finished(state.store().read()).unwrap();
        let unbounded = ByteCount::new(1_000_000);
        let first_row_only = ByteCount::new(1);
        let meta_and_ash_exactly = ByteCount::new(meta.len() + ash.len());

        let whole = BootPosition::new(Seq::new(3).unwrap(), None).unwrap();
        let early = BootPosition::new(Seq::new(2).unwrap(), None).unwrap();
        let boot = finished(read.read_boot_page(&tree, &whole, unbounded)).unwrap();
        let early_boot = finished(read.read_boot_page(&tree, &early, unbounded)).unwrap();
        let fitting_boot =
            finished(read.read_boot_page(&tree, &whole, meta_and_ash_exactly)).unwrap();
        let boot_rows = finished(read.count_boot_rows(&tree, Seq::new(3).unwrap())).unwrap();

        let after_meta = FeedMark::new(Seq::new(1).unwrap(), None);
        let after_oak = FeedMark::new(Seq::new(2).unwrap(), Some(oak.clone()));
        let live = finished(read.read_live_page(&tree, &after_meta, first_row_only)).unwrap();
        let rest = finished(read.read_live_page(&tree, &after_oak, unbounded)).unwrap();

        assert_eq!(boot.wire(), format!("{meta},{ash},{elm},{fir_wire}"));
        assert_eq!(boot.next(), None);
        assert_eq!(early_boot.wire(), format!("{meta},{ash}"));
        assert_eq!(fitting_boot.wire(), format!("{meta},{ash}"));
        assert_eq!(fitting_boot.next(), Seq::new(3));
        assert_eq!(boot_rows, 4);

        assert_eq!(live.wire(), oak_wire);
        assert_eq!(live.last(), Some(&after_oak));
        assert_eq!(live.next(), Seq::new(2));
        assert_eq!(rest.wire(), format!("{ash},{elm},{fir_wire}"));
        assert_eq!(
            rest.last(),
            Some(&FeedMark::new(Seq::new(3).unwrap(), Some(fir)))
        );
        assert_eq!(rest.next(), None);
    }

    #[test]
    fn a_boot_never_reads_past_its_as_of() {
        let state = seeded(
            br#"{
                "epoch": "ep-1",
                "clock": {"ms": 10000, "counter": 0},
                "scopes": {"tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}},
                "rows": {"tree:b_00000001": [
                    {"t": "meta", "id": "meta", "f": {"title": ["Plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}
                ]}
            }"#,
        );
        let tree = ScopeKey::parse("tree:b_00000001").unwrap();
        let past_as_of = FeedMark::new(Seq::new(3).unwrap(), None);

        let refused = BootPosition::new(Seq::new(2).unwrap(), Some(past_as_of.clone()));
        let at_as_of = BootPosition::new(Seq::new(3).unwrap(), Some(past_as_of.clone()));
        let tables = state.store().snapshot().unwrap();
        let through = ops::Bound::Included(Seq::new(2).unwrap());
        let budget = ByteCount::new(1_000_000);
        let page = tables.rows().page(&tree, Some(&past_as_of), through, Feed::Boot, budget);

        assert_eq!(
            refused,
            Err(PositionError::new(
                Seq::new(2).unwrap(),
                Seq::new(3).unwrap()
            ))
        );
        assert!(at_as_of.is_ok());
        assert_eq!(page.wire(), "");
        assert_eq!(page.last(), None);
    }

    #[test]
    fn a_store_starts_over_tables_of_any_load_of_its_registry_and_is_refused_over_another_registrys()
     {
        let state = seeded(
            br#"{
                "epoch": "ep-1",
                "clock": {"ms": 10000, "counter": 0},
                "scopes": {"tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}},
                "rows": {"tree:b_00000001": [
                    {"t": "meta", "id": "meta", "f": {"title": ["Plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}
                ]}
            }"#,
        );

        let probe = include_str!("../../../../api-contract/sync/probe.registry.json");
        let done_domain = r#"{ "type": "boolean", "nullable": true } }"#;
        let defaulted_done = r#"{ "type": "boolean", "nullable": true }, "default": false }"#;
        let document = probe.replacen(done_domain, defaulted_done, 1);
        let other_registry =
            Arc::new(Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap());

        let second_load = MemoryStore::new(probe_registry(), state.store().snapshot().unwrap());
        let other = MemoryStore::new(
            Arc::clone(&other_registry),
            state.store().snapshot().unwrap(),
        );

        let foreign = ForeignDeclaration::new(
            "meta",
            other_registry.fingerprint(),
            state.store().registry().fingerprint(),
        );
        let foreign = StoreFault::Fault(FaultCause::ForeignRow(Box::new(foreign)));
        assert_eq!([second_load.err(), other.err()], [None, Some(foreign)]);
    }

    #[test]
    fn a_rewritten_row_leaves_its_old_place_in_the_feed() {
        let state = seeded(
            br#"{
                "epoch": "ep-1",
                "clock": {"ms": 10000, "counter": 0},
                "scopes": {"tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}},
                "rows": {"tree:b_00000001": [
                    {"t": "meta", "id": "meta", "f": {"title": ["Plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}
                ]}
            }"#,
        );
        let tree = ScopeKey::parse("tree:b_00000001").unwrap();
        let rewritten = r#"{"f":{"title":["Big plan","2000:0:r_aaaaaaaaaaaa"]},"id":"meta","rc":1000,"ru":2000,"seq":2,"t":"meta"}"#;

        let rewritten_row = Row::decode(
            state.store().registry(),
            &Json::parse(rewritten.as_bytes()).unwrap(),
        );
        let mut batch = Batch::new();
        batch.put_row(RowWrite::new(tree.clone(), &rewritten_row.unwrap()));
        let write = finished(state.store().maintain()).unwrap();
        finished(write.commit(batch)).unwrap();

        let mut read = finished(state.store().read()).unwrap();
        let from_start = FeedMark::new(Seq::ZERO, None);
        let live = finished(read.read_live_page(&tree, &from_start, ByteCount::new(1_000_000)));

        assert_eq!(live.unwrap().wire(), rewritten);
    }

    #[test]
    fn a_dead_row_of_a_revivable_type_reads_back_from_its_body() {
        let state = seeded(
            br#"{
                "epoch": "ep-1",
                "clock": {"ms": 10000, "counter": 0},
                "scopes": {"tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 2,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}},
                "rows": {"tree:b_00000001": [
                    {"t": "tag", "id": "elm", "life": ["dead", "2600:0:r_aaaaaaaaaaaa"], "born": "2100:0:r_aaaaaaaaaaaa",
                     "f": {"label": ["Elm", "2100:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 2100, "ru": 2600}
                ]}
            }"#,
        );
        let tree = ScopeKey::parse("tree:b_00000001").unwrap();
        let tag = state.store().registry().type_decl("tag").unwrap();

        let mut read = finished(state.store().read()).unwrap();
        let rows = finished(read.find_rows(&tree, tag)).unwrap();

        let full_forms: Vec<Canonical> = rows.iter().map(Row::full_form).collect();
        let elm = r#"{"born":"2100:0:r_aaaaaaaaaaaa","f":{"label":["Elm","2100:0:r_aaaaaaaaaaaa"]},"id":"elm","life":["dead","2600:0:r_aaaaaaaaaaaa"],"rc":2100,"ru":2600,"seq":2,"t":"tag"}"#;
        assert_eq!(
            full_forms,
            [Canonical::new(&Json::parse(elm.as_bytes()).unwrap())]
        );
    }

    #[test]
    fn a_tree_locks_every_overlay_it_governs_stored_or_inserted_by_its_lock_pass_and_no_other() {
        let store = empty_store();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let big_tree = TreeId::new("b_00000001").unwrap();
        let small_tree = TreeId::new("b_00000002").unwrap();
        let product = probe_scope("John Doe");
        let board = probe_registry().type_id("board").unwrap();

        let mut batch = Batch::new();
        batch.put_scope(ScopeHead::overlay(john.clone(), big_tree.clone()));
        batch.put_scope(ScopeHead::overlay(john.clone(), small_tree));
        let write = finished(store.maintain()).unwrap();
        finished(write.commit(batch)).unwrap();

        let tree =
            ScopeHead::tree(big_tree.clone(), john.clone(), product.key().clone(), board).unwrap();
        let tree = tree.with_open(true);
        let janes_overlay = ScopeHead::overlay(jane.clone(), big_tree);
        let janes_overlay =
            Reader::new(Some(&jane)).writable(janes_overlay.key(), Some(&tree)).unwrap();
        let big_tree = Reader::new(Some(&john)).writable(tree.key(), Some(&tree)).unwrap();

        let mut locks = ScopeLocks::new();
        locks.create(&janes_overlay, LockMode::NoKeyUpdate);
        let mut write = finished(store.maintain()).unwrap();
        finished(write.scopes().lock(&locks)).unwrap();
        let governed = finished(write.scopes().lock_governed(&[big_tree])).unwrap();

        let keys: Vec<&str> = governed.iter().map(|head| head.key().as_str()).collect();
        assert_eq!(
            keys,
            [
                "acct:Jane Doe/overlay/b_00000001",
                "acct:John Doe/overlay/b_00000001"
            ]
        );
    }

    #[test]
    fn a_write_prunes_a_replicas_results_through_its_mark_before_it_puts_its_own() {
        let store = empty_store();
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let digest = PayloadDigest::parse(
            "d5b8194348de7a818ba3ab769faaf60754d2b8512a0957044fa2e96c278f736d",
        )
        .unwrap();
        let result = |n: u64, text: &str| {
            let key = ResultKey::new(replica, IntentNumber::new(n).unwrap());
            StoredResult::new(key, digest, Some(Json::String(text.into())), 0)
        };

        let mut batch = Batch::new();
        batch.put_result(result(1, "First"));
        batch.put_result(result(2, "Second"));
        batch.put_result(result(3, "Third"));
        let write = finished(store.maintain()).unwrap();
        finished(write.commit(batch)).unwrap();

        let mut batch = Batch::new();
        batch.put_result(result(1, "First again"));
        batch.prune_results(replica, IntentNumber::new(2).unwrap());
        let write = finished(store.maintain()).unwrap();
        finished(write.commit(batch)).unwrap();

        let mut write = finished(store.maintain()).unwrap();
        let keys: Vec<ResultKey> =
            (1..=3).map(|n| ResultKey::new(replica, IntentNumber::new(n).unwrap())).collect();
        let kept = finished(write.results().find(&keys)).unwrap();

        let answers: Vec<Option<&Json>> = kept.iter().map(StoredResult::result).collect();
        assert_eq!(
            answers,
            [
                Some(&Json::String("First again".into())),
                Some(&Json::String("Third".into()))
            ]
        );
    }

    #[test]
    fn a_revision_reads_by_its_key_and_a_prune_keeps_the_latest_of_its_field_alone() {
        let store = empty_store();
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let scope = probe_scope("John Doe").key().clone();
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let row = RowAddress::new(scope, RecordKey::new(card.id(), id));
        let title = TextField::new(row.clone(), card.field("title").unwrap().id());
        let body = TextField::new(row, card.field("body").unwrap().id());
        let key =
            |field: &TextField, rev: u64| RevisionKey::new(field.clone(), Seq::new(rev).unwrap());
        let revision = |field: &TextField, rev: u64, text: &str| {
            let archived_at = EpochMs::new(1000 * rev).unwrap();
            Revision::new(key(field, rev), text, Object::default(), archived_at)
        };

        let mut batch = Batch::new();
        batch.keep_revision(revision(&title, 1, "Big task"));
        batch.keep_revision(revision(&title, 2, "Bigger task"));
        batch.keep_revision(revision(&body, 1, "Original body"));
        let write = finished(store.maintain()).unwrap();
        finished(write.commit(batch)).unwrap();

        let mut write = finished(store.maintain()).unwrap();
        let named = finished(write.revisions().find(&[key(&title, 1), key(&body, 9)])).unwrap();

        let mut batch = Batch::new();
        batch.keep_revision(revision(&title, 3, "Biggest task"));
        batch.prune_revisions(RevisionPrune::Latest(BTreeMap::from([(title.clone(), 2)])));
        finished(write.commit(batch)).unwrap();
        let mut write = finished(store.maintain()).unwrap();
        let every_key = [
            key(&title, 1),
            key(&title, 2),
            key(&title, 3),
            key(&body, 1),
        ];
        let kept = finished(write.revisions().find(&every_key)).unwrap();

        let named_texts: Vec<&str> = named.iter().map(Revision::text).collect();
        let kept_texts: Vec<&str> = kept.iter().map(Revision::text).collect();
        assert_eq!(named_texts, ["Big task"]);
        assert_eq!(kept_texts, ["Original body", "Bigger task", "Biggest task"]);
    }

    #[test]
    fn a_spent_id_is_held_where_it_died_and_reads_as_no_row() {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let store = empty_store();
        let scope = probe_scope("John Doe").key().clone();
        let spent_id = RecordId::new(&Json::String("card0002".into())).unwrap();
        let address = RowAddress::new(scope.clone(), RecordKey::new(card.id(), spent_id.clone()));
        let thin = r#"{"born":"1500:0:r_aaaaaaaaaaaa","id":"card0002","life":["dead","1700:0:r_aaaaaaaaaaaa"],"seq":2,"t":"card"}"#;

        let thin = Canonical::new(&Json::parse(thin.as_bytes()).unwrap());
        let spent = RowWrite::spent(
            scope.clone(),
            Arc::clone(card),
            spent_id.clone(),
            Seq::new(2).unwrap(),
            thin,
        );
        let mut batch = Batch::new();
        batch.put_row(spent);
        let write = finished(store.maintain()).unwrap();
        finished(write.commit(batch)).unwrap();

        let mut write = finished(store.maintain()).unwrap();
        let spent_key = RecordKey::new(card.id(), spent_id.clone());
        let holders = finished(write.rows().find_holders(slice::from_ref(&spent_key)));
        let mut read = finished(store.read()).unwrap();
        let rows = finished(read.find_rows_by_ids(&scope, card, &[spent_id])).unwrap();

        assert_eq!(holders.unwrap(), [address]);
        assert_eq!(rows, []);
    }
}
