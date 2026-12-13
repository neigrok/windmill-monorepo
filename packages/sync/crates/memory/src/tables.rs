use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, ready};
use std::ops::{self, RangeBounds};
use std::sync::Arc;

use sync_core::declarations::identity::IdentityKind;
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, ScopeKey, ScopePlace, TypeId};
use sync_core::seq::{IntentNumber, Seq, Serial};
use sync_server::errors::StoreFault;
use sync_server::ports::clock::ClockFloor;
use sync_server::ports::store::{
    Account, Batch, Bound, Epoch, FeedMark, FeedPage, HeldScope, MetaRepository, Replica,
    ReplicaRepository, Request, RequestKey, RequestRepository, ResultKey, ResultRepository,
    Revision, RevisionKey, RevisionRepository, RowAddress, RowRepository, RowState, ScopeHead,
    ScopeLocks, ScopeRepository, SerialGroup, Stored, StoredResult, StoredRow, TableWrite,
    TextField,
};

// Every table at one commit, each behind its own `Arc`; the product's is opaque to the store.
#[derive(Clone)]
pub struct Tables<P> {
    commit: u64,
    meta: Arc<MetaTable>,
    accounts: Arc<AccountTable>,
    scopes: Arc<ScopeTable>,
    rows: Arc<RowTable>,
    revisions: Arc<RevisionTable>,
    replicas: Arc<ReplicaTable>,
    results: Arc<ResultTable>,
    requests: Arc<RequestTable>,
    product: Arc<P>,
}

impl<P: Clone> Tables<P> {
    pub fn new(epoch: Epoch, accounts: AccountTable, product: P) -> Self {
        Self {
            commit: 0,
            meta: Arc::new(MetaTable::new(epoch)),
            accounts: Arc::new(accounts),
            scopes: Arc::new(ScopeTable::default()),
            rows: Arc::new(RowTable::default()),
            revisions: Arc::new(RevisionTable::default()),
            replicas: Arc::new(ReplicaTable::default()),
            results: Arc::new(ResultTable::default()),
            requests: Arc::new(RequestTable::default()),
            product: Arc::new(product),
        }
    }

    // The rows a transaction inserted ahead of its commit, as its lock pass and its bind did.
    pub fn insert(&mut self, inserted: &Inserted) {
        if !inserted.scopes().is_empty() {
            let scopes = Arc::make_mut(&mut self.scopes);
            for head in inserted.scopes().all() {
                scopes.insert(head.clone());
            }
        }

        if !inserted.replicas().is_empty() {
            let replicas = Arc::make_mut(&mut self.replicas);
            for replica in inserted.replicas().values() {
                replicas.insert(replica.clone());
            }
        }
    }

    // Each table the batch touches takes its writes; the others stay shared with every snapshot.
    pub fn apply(&mut self, batch: &Batch) {
        if !batch.scopes().is_empty() {
            Arc::make_mut(&mut self.scopes).apply(batch);
        }
        if !batch.rows().is_empty() {
            Arc::make_mut(&mut self.rows).apply(batch);
        }
        if !batch.revisions().is_empty() {
            Arc::make_mut(&mut self.revisions).apply(batch);
        }
        if !batch.replicas().is_empty() {
            Arc::make_mut(&mut self.replicas).apply(batch);
        }
        if !batch.results().is_empty() {
            Arc::make_mut(&mut self.results).apply(batch);
        }
        if !batch.requests().is_empty() {
            Arc::make_mut(&mut self.requests).apply(batch);
        }
    }

    pub fn replace_product(&mut self, product: Arc<P>) {
        self.product = product;
    }

    // One commit more, which every transaction begun before it now loses to.
    pub fn advance(&mut self) {
        self.commit += 1;
    }

    pub fn commit(&self) -> u64 {
        self.commit
    }

    pub fn meta(&self) -> &MetaTable {
        &self.meta
    }

    pub fn accounts(&self) -> &AccountTable {
        &self.accounts
    }

    pub fn scopes(&self) -> &ScopeTable {
        &self.scopes
    }

    pub fn rows(&self) -> &RowTable {
        &self.rows
    }

    pub fn revisions(&self) -> &RevisionTable {
        &self.revisions
    }

    pub fn replicas(&self) -> &ReplicaTable {
        &self.replicas
    }

    pub fn results(&self) -> &ResultTable {
        &self.results
    }

    pub fn requests(&self) -> &RequestTable {
        &self.requests
    }

    pub fn product(&self) -> &P {
        &self.product
    }

    // The product's table for a write, copied first while a snapshot or the store still shares it.
    pub fn product_mut(&mut self) -> &mut P {
        Arc::make_mut(&mut self.product)
    }

    pub fn shared_product(&self) -> &Arc<P> {
        &self.product
    }
}

// What insert-then-lock inserted ahead of the commit: its own reads see it, its commit writes it.
#[derive(Default)]
pub struct Inserted {
    scopes: ScopeTable,
    replicas: BTreeMap<ReplicaId, Replica>,
}

impl Inserted {
    pub fn insert_scope(&mut self, head: ScopeHead) {
        self.scopes.insert(head);
    }

    pub fn insert_replica(&mut self, replica: Replica) {
        self.replicas.insert(*replica.id(), replica);
    }

    pub fn scopes(&self) -> &ScopeTable {
        &self.scopes
    }

    pub fn replicas(&self) -> &BTreeMap<ReplicaId, Replica> {
        &self.replicas
    }

    pub fn is_empty(&self) -> bool {
        self.scopes.is_empty() && self.replicas.is_empty()
    }
}

pub struct MetaTable {
    epoch: Epoch,
}

impl MetaTable {
    pub fn new(epoch: Epoch) -> Self {
        Self { epoch }
    }

    pub fn epoch(&self) -> &Epoch {
        &self.epoch
    }
}

impl MetaRepository for &MetaTable {
    fn find_epoch(&mut self) -> impl Future<Output = Result<Epoch, StoreFault>> + Send {
        ready(Ok(self.epoch.clone()))
    }
}

#[derive(Default)]
pub struct AccountTable {
    accounts: BTreeMap<AccountId, Account>,
}

impl AccountTable {
    pub fn insert(&mut self, account: Account) {
        self.accounts.insert(account.id().clone(), account);
    }

    pub fn find(&self, ids: &[AccountId]) -> Vec<Account> {
        let wanted: BTreeSet<&AccountId> = ids.iter().collect();
        wanted.into_iter().filter_map(|id| self.accounts.get(id)).cloned().collect()
    }

    pub fn all(&self) -> impl Iterator<Item = &Account> {
        self.accounts.values()
    }
}

// Scope heads by key, each tree's overlays indexed for the tree's death, and the clock floor.
#[derive(Clone, Default)]
pub struct ScopeTable {
    heads: BTreeMap<ScopeKey, ScopeHead>,
    overlays: BTreeMap<ScopeKey, BTreeSet<ScopeKey>>,
    clock_ms: u64,
}

impl ScopeTable {
    pub fn insert(&mut self, head: ScopeHead) {
        match head.key().place() {
            ScopePlace::Overlay { tree, .. } => {
                let tree = ScopeKey::named(&ScopePlace::Tree(tree));
                self.overlays.entry(tree).or_default().insert(head.key().clone());
            }
            ScopePlace::Product { .. } | ScopePlace::Tree(_) => {}
        }

        self.clock_ms = self.clock_ms.max(head.clock_ms());
        self.heads.insert(head.key().clone(), head);
    }

    pub fn head(&self, key: &ScopeKey) -> Option<&ScopeHead> {
        self.heads.get(key)
    }

    // The heads found, in ascending key order, each once.
    pub fn find(&self, keys: &[ScopeKey]) -> Vec<ScopeHead> {
        let wanted: BTreeSet<&ScopeKey> = keys.iter().collect();
        wanted.into_iter().filter_map(|key| self.heads.get(key)).cloned().collect()
    }

    // Every overlay these trees govern, in ascending key order.
    pub fn find_governed(&self, trees: &[ScopeKey]) -> Vec<ScopeHead> {
        let overlays: Vec<ScopeKey> =
            trees.iter().filter_map(|tree| self.overlays.get(tree)).flatten().cloned().collect();
        self.find(&overlays)
    }

    pub fn clock_floor(&self) -> ClockFloor {
        ClockFloor::new(self.clock_ms)
    }

    pub fn all(&self) -> impl Iterator<Item = &ScopeHead> {
        self.heads.values()
    }

    pub fn is_empty(&self) -> bool {
        self.heads.is_empty()
    }

    pub fn apply(&mut self, batch: &Batch) {
        for head in batch.scopes().values() {
            self.insert(head.clone());
        }
    }
}

// A write transaction's scopes: the snapshot, and the scopes its lock passes inserted.
pub struct MemoryScopes<'t> {
    table: &'t ScopeTable,
    inserted: &'t mut Inserted,
}

impl<'t> MemoryScopes<'t> {
    pub fn new(table: &'t ScopeTable, inserted: &'t mut Inserted) -> Self {
        Self { table, inserted }
    }

    // A head as this transaction sees it: stored, or inserted by one of its lock passes.
    pub fn head(&self, key: &ScopeKey) -> Option<&ScopeHead> {
        self.table.head(key).or_else(|| self.inserted.scopes().head(key))
    }
}

// A memory store serializes its writers at commit, so a lock takes nothing and reads the snapshot.
impl ScopeRepository for MemoryScopes<'_> {
    fn find(
        &mut self,
        keys: &[ScopeKey],
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send {
        let wanted: BTreeSet<&ScopeKey> = keys.iter().collect();
        let found = wanted.into_iter().filter_map(|key| self.head(key)).cloned().collect();

        ready(Ok(found))
    }

    fn lock(
        &mut self,
        locks: &ScopeLocks,
    ) -> impl Future<Output = Result<Vec<HeldScope>, StoreFault>> + Send {
        let mut held = Vec::new();
        for (key, lock) in locks.locks() {
            if let Some(head) = self.head(key) {
                held.push(HeldScope::new(head.clone(), false));
                continue;
            }

            let Some(created) = lock.created() else {
                continue;
            };
            self.inserted.insert_scope(created.clone());
            held.push(HeldScope::new(created.clone(), true));
        }

        ready(Ok(held))
    }

    // The overlays stored and those this transaction's lock passes inserted, as one key order.
    fn lock_governed(
        &mut self,
        trees: &[ScopeKey],
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send {
        let stored = self.table.find_governed(trees);
        let inserted = self.inserted.scopes().find_governed(trees);

        let mut governed: Vec<ScopeHead> = stored.into_iter().chain(inserted).collect();
        governed.sort_by(|left, right| left.key().cmp(right.key()));
        ready(Ok(governed))
    }
}

// One scope's rows by type and id, and its feed: each seq's rows by type, then by id bytes.
#[derive(Clone, Default)]
pub struct ScopeRows {
    by_type: BTreeMap<TypeId, BTreeMap<RecordId, StoredRow>>,
    feed: BTreeMap<Seq, BTreeSet<RecordKey>>,
}

impl ScopeRows {
    // A row takes its place in the feed at its seq, leaving the place its earlier write held.
    pub fn insert(&mut self, row: StoredRow) {
        let key = row.address().key().clone();

        let typed = self.by_type.entry(key.type_id()).or_default();
        if let Some(stored) = typed.get(key.id()) {
            let at_seq = self.feed.entry(stored.seq()).or_default();
            at_seq.remove(&key);
            if at_seq.is_empty() {
                self.feed.remove(&stored.seq());
            }
        }

        self.feed.entry(row.seq()).or_default().insert(key.clone());
        typed.insert(key.id().clone(), row);
    }

    pub fn row(&self, key: &RecordKey) -> Option<&StoredRow> {
        self.by_type.get(&key.type_id())?.get(key.id())
    }

    // Every row, by type and then by the bytes of its id.
    pub fn all(&self) -> impl Iterator<Item = &StoredRow> {
        self.by_type.values().flat_map(BTreeMap::values)
    }

    pub fn find_by_type(&self, type_id: TypeId) -> Vec<StoredRow> {
        let typed = self.by_type.get(&type_id);
        typed.into_iter().flat_map(BTreeMap::values).cloned().collect()
    }

    // The kept rows after the mark through `through`, while the page takes; none past `through`.
    pub fn page(
        &self,
        after: Option<&FeedMark>,
        through: ops::Bound<Seq>,
        feed: Feed,
        mut page: FeedPage,
    ) -> FeedPage {
        let from = match after {
            None => ops::Bound::Unbounded,
            Some(mark) if mark.key().is_some() => ops::Bound::Included(mark.seq()),
            Some(mark) => ops::Bound::Excluded(mark.seq()),
        };
        let up_to_through = (ops::Bound::Unbounded, through);
        let in_range = self.feed.range((from, ops::Bound::Unbounded));
        for (seq, keys) in in_range.take_while(|(seq, _)| up_to_through.contains(*seq)) {
            let within = match after.and_then(FeedMark::key) {
                Some(key) if after.map(FeedMark::seq) == Some(*seq) => ops::Bound::Excluded(key),
                Some(_) | None => ops::Bound::Unbounded,
            };

            for key in keys.range::<RecordKey, _>((within, ops::Bound::Unbounded)) {
                let Some(row) = self.row(key) else {
                    continue;
                };
                if !feed.keeps(row) {
                    continue;
                }
                if !page.offer(row) {
                    return page;
                }
            }
        }

        page
    }

    pub fn count(&self, through: Seq, feed: Feed) -> u64 {
        let keys = self.feed.range(..=through).flat_map(|(_, keys)| keys);
        let kept = keys.filter_map(|key| self.row(key)).filter(|row| feed.keeps(row));
        kept.fold(0, |count, _| count + 1)
    }
}

// Which rows a feed read keeps: a live page every row, a boot present rows and derived dead ones.
#[derive(Clone, Copy)]
pub enum Feed {
    Live,
    Boot,
}

impl Feed {
    pub fn keeps(self, row: &StoredRow) -> bool {
        let boot_keeps_dead = match row.type_decl().identity().kind() {
            IdentityKind::Derived => true,
            IdentityKind::Minted | IdentityKind::Keyed | IdentityKind::Singleton => false,
        };

        match (self, row.state()) {
            (Self::Live, RowState::Present { .. } | RowState::Dead { .. } | RowState::Spent) => {
                true
            }
            (Self::Boot, RowState::Present { .. }) => true,
            (Self::Boot, RowState::Dead { .. } | RowState::Spent) => boot_keeps_dead,
        }
    }
}

// Every row of every scope, present, dead and spent, and where each global id is held.
#[derive(Clone, Default)]
pub struct RowTable {
    scopes: BTreeMap<ScopeKey, ScopeRows>,
    holders: BTreeMap<RecordKey, BTreeSet<ScopeKey>>,
}

impl RowTable {
    pub fn insert(&mut self, row: StoredRow) {
        let scope = row.address().scope().clone();
        let key = row.address().key().clone();

        self.scopes.entry(scope.clone()).or_default().insert(row);
        self.holders.entry(key).or_default().insert(scope);
    }

    pub fn find(&self, address: &RowAddress) -> Option<&StoredRow> {
        self.scopes.get(address.scope())?.row(address.key())
    }

    pub fn scope(&self, scope: &ScopeKey) -> Option<&ScopeRows> {
        self.scopes.get(scope)
    }

    pub fn find_by_type(&self, scope: &ScopeKey, type_id: TypeId) -> Vec<StoredRow> {
        let rows = self.scopes.get(scope);
        rows.map(|rows| rows.find_by_type(type_id)).unwrap_or_default()
    }

    // Each group's greatest serial among the alive rows of its scope and type sharing its next values.
    pub fn find_max_serials(
        &self,
        groups: &[SerialGroup],
    ) -> Result<BTreeMap<SerialGroup, Serial>, StoreFault> {
        let mut greatest = BTreeMap::new();
        for group in groups {
            for stored in self.find_by_type(group.scope(), group.type_id()) {
                let Stored::Row(row) = stored.stored()? else {
                    continue;
                };
                let record = row.record();
                let Some(serial) = record.type_decl().field_by_id(group.field()) else {
                    continue;
                };
                let Some(value) = record.serial(serial) else {
                    continue;
                };
                if !record.is_alive() || record.serial_next(serial) != *group.next() {
                    continue;
                }

                let max = greatest.entry(group.clone()).or_insert(value);
                *max = value.max(*max);
            }
        }
        Ok(greatest)
    }

    // Where a global id is held: every scope with a row of it, present, dead or spent.
    pub fn find_key_holders(&self, key: &RecordKey) -> Vec<RowAddress> {
        let scopes = self.holders.get(key).into_iter().flatten();
        scopes.map(|scope| RowAddress::new(scope.clone(), key.clone())).collect()
    }

    pub fn page(
        &self,
        scope: &ScopeKey,
        after: Option<&FeedMark>,
        through: ops::Bound<Seq>,
        feed: Feed,
        page: FeedPage,
    ) -> FeedPage {
        let Some(rows) = self.scopes.get(scope) else {
            return page;
        };
        rows.page(after, through, feed, page)
    }

    pub fn count(&self, scope: &ScopeKey, through: Seq, feed: Feed) -> u64 {
        let Some(rows) = self.scopes.get(scope) else {
            return 0;
        };
        rows.count(through, feed)
    }

    pub fn scope_keys(&self) -> impl Iterator<Item = &ScopeKey> {
        self.scopes.keys()
    }

    pub fn apply(&mut self, batch: &Batch) {
        for row in batch.rows().values() {
            self.insert(row.clone());
        }
    }
}

impl RowRepository for &RowTable {
    fn lock(
        &mut self,
        rows: &[RowAddress],
    ) -> impl Future<Output = Result<Vec<StoredRow>, StoreFault>> + Send {
        let wanted: BTreeSet<&RowAddress> = rows.iter().collect();
        let found = wanted.into_iter().filter_map(|address| self.find(address)).cloned().collect();

        ready(Ok(found))
    }

    fn lock_ids(
        &mut self,
        _keys: &[RecordKey],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send {
        ready(Ok(()))
    }

    fn find_holders(
        &mut self,
        keys: &[RecordKey],
    ) -> impl Future<Output = Result<Vec<RowAddress>, StoreFault>> + Send {
        let wanted: BTreeSet<&RecordKey> = keys.iter().collect();
        let held = wanted.into_iter().flat_map(|key| self.find_key_holders(key)).collect();

        ready(Ok(held))
    }

    fn find_max_serials(
        &mut self,
        groups: &[SerialGroup],
    ) -> impl Future<Output = Result<BTreeMap<SerialGroup, Serial>, StoreFault>> + Send {
        ready(RowTable::find_max_serials(self, groups))
    }

    fn find_by_type(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> impl Future<Output = Result<Vec<StoredRow>, StoreFault>> + Send {
        ready(Ok(RowTable::find_by_type(self, scope, type_id)))
    }
}

#[derive(Clone, Default)]
pub struct RevisionTable {
    revisions: BTreeMap<RevisionKey, Revision>,
}

impl RevisionTable {
    pub fn insert(&mut self, revision: Revision) {
        self.revisions.insert(revision.key().clone(), revision);
    }

    // The field's kept revisions, by rev.
    pub fn find_by_field<'t>(&'t self, field: &'t TextField) -> impl Iterator<Item = &'t Revision> {
        let first = RevisionKey::new(field.clone(), Seq::ZERO);
        let from_first = self.revisions.range(first..);
        from_first
            .map(|(_, revision)| revision)
            .take_while(move |revision| revision.key().field() == field)
    }

    pub fn all(&self) -> impl Iterator<Item = &Revision> {
        self.revisions.values()
    }

    pub fn apply(&mut self, batch: &Batch) {
        for (key, write) in batch.revisions() {
            match write {
                TableWrite::Put(revision) => self.insert(revision.clone()),
                TableWrite::Delete => {
                    self.revisions.remove(key);
                }
            }
        }

        for (field, latest) in batch.revision_prunes() {
            let kept: Vec<RevisionKey> =
                self.find_by_field(field).map(|revision| revision.key().clone()).collect();
            let past_latest = kept.len().saturating_sub(*latest);
            for key in kept.into_iter().take(past_latest) {
                self.revisions.remove(&key);
            }
        }
    }
}

impl RevisionRepository for &RevisionTable {
    fn find(
        &mut self,
        keys: &[RevisionKey],
    ) -> impl Future<Output = Result<Vec<Revision>, StoreFault>> + Send {
        let wanted: BTreeSet<&RevisionKey> = keys.iter().collect();
        let kept = wanted.into_iter().filter_map(|key| self.revisions.get(key)).cloned().collect();

        ready(Ok(kept))
    }
}

#[derive(Clone, Default)]
pub struct ReplicaTable {
    replicas: BTreeMap<ReplicaId, Replica>,
}

impl ReplicaTable {
    pub fn insert(&mut self, replica: Replica) {
        self.replicas.insert(*replica.id(), replica);
    }

    pub fn replica(&self, id: &ReplicaId) -> Option<&Replica> {
        self.replicas.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Replica> {
        self.replicas.values()
    }

    pub fn apply(&mut self, batch: &Batch) {
        for (id, write) in batch.replicas() {
            match write {
                TableWrite::Put(replica) => self.insert(replica.clone()),
                TableWrite::Delete => {
                    self.replicas.remove(id);
                }
            }
        }
    }
}

// A write transaction's replicas: the snapshot, and the replicas its binds inserted.
pub struct MemoryReplicas<'t> {
    table: &'t ReplicaTable,
    inserted: &'t mut Inserted,
}

impl<'t> MemoryReplicas<'t> {
    pub fn new(table: &'t ReplicaTable, inserted: &'t mut Inserted) -> Self {
        Self { table, inserted }
    }

    // A replica as this transaction sees it: stored, or inserted by one of its binds.
    pub fn replica(&self, id: &ReplicaId) -> Option<&Replica> {
        self.table.replica(id).or_else(|| self.inserted.replicas().get(id))
    }
}

impl ReplicaRepository for MemoryReplicas<'_> {
    fn bind(
        &mut self,
        replica: &ReplicaId,
        account: &AccountId,
    ) -> impl Future<Output = Result<Bound, StoreFault>> + Send {
        if let Some(stored) = self.replica(replica) {
            return ready(Ok(Bound::new(stored.clone(), false)));
        }

        let inserted = Replica::new(*replica, account.clone());
        self.inserted.insert_replica(inserted.clone());
        ready(Ok(Bound::new(inserted, true)))
    }

    fn lock(
        &mut self,
        replica: &ReplicaId,
    ) -> impl Future<Output = Result<Option<Replica>, StoreFault>> + Send {
        ready(Ok(self.replica(replica).cloned()))
    }
}

#[derive(Clone, Default)]
pub struct ResultTable {
    results: BTreeMap<ResultKey, StoredResult>,
}

impl ResultTable {
    pub fn insert(&mut self, result: StoredResult) {
        self.results.insert(*result.key(), result);
    }

    pub fn all(&self) -> impl Iterator<Item = &StoredResult> {
        self.results.values()
    }

    // A replica's write prunes its results through the mark, then puts its own.
    pub fn apply(&mut self, batch: &Batch) {
        for (replica, write) in batch.results() {
            if let Some(through) = write.pruned_through() {
                let first = ResultKey::new(*replica, IntentNumber::ZERO);
                let last = ResultKey::new(*replica, through);
                let pruned: Vec<ResultKey> =
                    self.results.range(first..=last).map(|(key, _)| *key).collect();
                for key in pruned {
                    self.results.remove(&key);
                }
            }

            for result in write.results().values() {
                self.insert(result.clone());
            }
        }
    }
}

impl ResultRepository for &ResultTable {
    fn find(
        &mut self,
        keys: &[ResultKey],
    ) -> impl Future<Output = Result<Vec<StoredResult>, StoreFault>> + Send {
        let wanted: BTreeSet<&ResultKey> = keys.iter().collect();
        let found = wanted.into_iter().filter_map(|key| self.results.get(key)).cloned().collect();

        ready(Ok(found))
    }
}

#[derive(Clone, Default)]
pub struct RequestTable {
    requests: BTreeMap<RequestKey, Request>,
}

impl RequestTable {
    pub fn insert(&mut self, request: Request) {
        self.requests.insert(request.key().clone(), request);
    }

    pub fn all(&self) -> impl Iterator<Item = &Request> {
        self.requests.values()
    }

    pub fn apply(&mut self, batch: &Batch) {
        for request in batch.requests().values() {
            self.insert(request.clone());
        }
    }
}

impl RequestRepository for &RequestTable {
    fn lock(
        &mut self,
        key: &RequestKey,
    ) -> impl Future<Output = Result<Option<Request>, StoreFault>> + Send {
        ready(Ok(self.requests.get(key).cloned()))
    }
}
