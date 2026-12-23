use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, ready};
use std::ops::{self, RangeBounds};
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::fields::FieldDecl;
use sync_core::digest::AccountMark;
use sync_core::id::{
    AccountId, FieldId, RecordId, RecordKey, ReplicaId, ScopeKey, ScopePlace, TreeId, TypeId,
};
use sync_core::limits::ByteCount;
use sync_core::record::PeerSerial;
use sync_core::seq::{IntentNumber, Seq, Serial};
use sync_server::access::Writable;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::ClockFloor;
use sync_server::ports::store::{
    Account, AccountFence, AccountRepository, AccountState, Batch, Bound, Dated, Epoch, Feed,
    FeedMark, FeedPage, FeedPageBuilder, FenceRepository, Footprint, FoundRows, HeldScope,
    Removals, Replica, ReplicaRepository, Request, RequestKey, RequestRepository, ResultKey,
    ResultRepository, Revision, RevisionKey, RevisionRepository, RowAddress, RowRepository,
    RowState, RowWrite, ScopeHead, ScopeLocks, ScopeRepository, ScopeState, SerialGroup,
    StoredResult, StoredRow, TableWrite, Tally, TextField,
};
use sync_server::revisions::{RevisionPrune, WeighedRevision};

// Every table at one commit, each behind its own `Arc`; the product's is opaque to the store.
#[derive(Clone)]
pub struct Tables<P> {
    commit: u64,
    meta: Arc<MetaTable>,
    accounts: Arc<AccountTable>,
    erased_accounts: Arc<ErasedAccountTable>,
    account_fences: Arc<AccountFenceTable>,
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
            erased_accounts: Arc::new(ErasedAccountTable::default()),
            account_fences: Arc::new(AccountFenceTable::default()),
            scopes: Arc::new(ScopeTable::default()),
            rows: Arc::new(RowTable::default()),
            revisions: Arc::new(RevisionTable::default()),
            replicas: Arc::new(ReplicaTable::default()),
            results: Arc::new(ResultTable::default()),
            requests: Arc::new(RequestTable::default()),
            product: Arc::new(product),
        }
    }

    // What a transaction wrote ahead of its commit, as its lock pass and its bind did.
    pub fn insert(&mut self, early: &EarlyWrites) {
        if !early.scopes().is_empty() {
            let scopes = Arc::make_mut(&mut self.scopes);
            for head in early.scopes().all() {
                scopes.insert(head.clone());
            }
        }

        if !early.replicas().is_empty() {
            let replicas = Arc::make_mut(&mut self.replicas);
            for replica in early.replicas().values() {
                replicas.insert(replica.clone());
            }
        }
    }

    // Each table the batch touches takes its writes; the others stay shared with every snapshot.
    pub fn apply(&mut self, batch: &Batch) {
        if !batch.accounts().is_empty() {
            Arc::make_mut(&mut self.accounts).apply(batch);
        }
        if !batch.erasures().is_empty() {
            Arc::make_mut(&mut self.erased_accounts).apply(batch);
        }
        if !batch.fences().is_empty() {
            Arc::make_mut(&mut self.account_fences).apply(batch);
        }
        if !batch.scopes().is_empty() || !batch.purges().is_empty() {
            Arc::make_mut(&mut self.scopes).apply(batch);
        }
        if !batch.purges().is_empty() || !batch.rows().is_empty() {
            Arc::make_mut(&mut self.rows).apply(batch);
        }
        if !batch.purges().is_empty() || batch.writes_revisions() {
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

    // What the batch removes beside its own keys, counted as it stands here.
    pub fn count_removals(&self, batch: &Batch) -> Removals {
        let dropped = batch.replicas().iter().filter(|(_, write)| write.is_delete());
        let results = dropped.map(|(replica, _)| self.results.count(replica));
        let rows = batch.purges().keys().map(|scope| self.rows.count(scope));
        let revisions = batch.purges().keys().map(|scope| self.revisions.count(scope));

        Removals::new(batch)
            .with_results(results.sum())
            .with_rows(rows.sum())
            .with_revisions(revisions.sum())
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

    pub fn erased_accounts(&self) -> &ErasedAccountTable {
        &self.erased_accounts
    }

    pub fn account_fences(&self) -> &AccountFenceTable {
        &self.account_fences
    }

    // Whether the account's writes open: none once its erasure is marked, none while its fence stands.
    pub fn account_state(&self, account: &AccountId) -> AccountState {
        if self.erased_accounts.is_erased(account) {
            return AccountState::Erased;
        }
        if self.account_fences.is_standing(account) {
            return AccountState::Fenced;
        }

        AccountState::Open
    }

    // What the tables hold of the account: a scope it owns, alive or dead, a replica or a request.
    pub fn footprint(&self, account: &AccountId) -> Footprint {
        let holds_scopes = self.scopes.holds_owned(account);
        let holds_replicas = self.replicas.holds_owned(account);
        let holds_requests = self.requests.holds_owned(account);
        Footprint::new(holds_scopes, holds_replicas, holds_requests)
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

    pub fn shared_product(&self) -> &Arc<P> {
        &self.product
    }
}

// The scopes a transaction's lock passes inserted and the replicas its binds inserted or saw; its reads see them.
#[derive(Default)]
pub struct EarlyWrites {
    scopes: ScopeTable,
    replicas: BTreeMap<ReplicaId, Replica>,
}

impl EarlyWrites {
    pub fn insert_scope(&mut self, head: ScopeHead) {
        self.scopes.insert(head);
    }

    pub fn put_replica(&mut self, replica: Replica) {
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

// The accounts by id.
#[derive(Clone, Default)]
pub struct AccountTable {
    accounts: BTreeMap<AccountId, Account>,
}

impl AccountTable {
    pub fn insert(&mut self, account: Account) {
        self.accounts.insert(account.id().clone(), account);
    }

    pub fn apply(&mut self, batch: &Batch) {
        for (id, write) in batch.accounts() {
            match write {
                TableWrite::Put(account) => self.insert(account.clone()),
                TableWrite::Delete => {
                    self.accounts.remove(id);
                }
            }
        }
    }

    pub fn find(&self, ids: &[AccountId]) -> Vec<Account> {
        let wanted: BTreeSet<&AccountId> = ids.iter().collect();
        wanted.into_iter().filter_map(|id| self.accounts.get(id)).cloned().collect()
    }

    pub fn all(&self) -> impl Iterator<Item = &Account> {
        self.accounts.values()
    }
}

// The mark of each account erased, kept for good.
#[derive(Clone, Default)]
pub struct ErasedAccountTable {
    marks: BTreeSet<AccountMark>,
}

impl ErasedAccountTable {
    pub fn is_erased(&self, account: &AccountId) -> bool {
        self.marks.contains(&AccountMark::new(account))
    }

    pub fn apply(&mut self, batch: &Batch) {
        let marks = batch.erasures().iter().map(AccountMark::new);
        self.marks.extend(marks);
    }
}

// Each account's fence by its mark at the order last asked, standing or kept released, until the account is erased.
#[derive(Clone, Default)]
pub struct AccountFenceTable {
    fences: BTreeMap<AccountMark, AccountFence>,
}

impl AccountFenceTable {
    pub fn is_standing(&self, account: &AccountId) -> bool {
        let fence = self.fences.get(&AccountMark::new(account));
        fence.is_some_and(AccountFence::is_standing)
    }

    pub fn apply(&mut self, batch: &Batch) {
        for (account, write) in batch.fences() {
            let mark = AccountMark::new(account);
            match write {
                TableWrite::Put(fence) => {
                    self.fences.insert(mark, fence.clone());
                }
                TableWrite::Delete => {
                    self.fences.remove(&mark);
                }
            }
        }
    }
}

impl FenceRepository for &AccountFenceTable {
    fn find(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Option<AccountFence>, StoreFault>> + Send {
        let fence = self.fences.get(&AccountMark::new(account));
        ready(Ok(fence.cloned()))
    }
}

// Heads by key, overlays by tree for its death, scopes by owner for erasure, dead scopes by death, and the clock floor.
#[derive(Clone, Default)]
pub struct ScopeTable {
    heads: BTreeMap<ScopeKey, ScopeHead>,
    overlays: BTreeMap<ScopeKey, BTreeSet<ScopeKey>>,
    owned: BTreeMap<AccountId, BTreeSet<ScopeKey>>,
    dead: DatedKeys<ScopeKey>,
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
        self.owned.entry(head.owner().clone()).or_default().insert(head.key().clone());

        match self.heads.get(head.key()).map(ScopeHead::state) {
            Some(ScopeState::Dead { at }) => {
                self.dead.remove(at, head.key());
            }
            Some(ScopeState::Alive | ScopeState::Purged { .. }) | None => {}
        }
        match head.state() {
            ScopeState::Dead { at } => {
                self.dead.insert(at, head.key());
            }
            ScopeState::Alive | ScopeState::Purged { .. } => {}
        }

        self.clock_ms = self.clock_ms.max(head.clock_ms());
        self.heads.insert(head.key().clone(), head);
    }

    // A head gone with its rows, from every index that holds it.
    pub fn remove(&mut self, key: &ScopeKey) {
        let Some(head) = self.heads.remove(key) else {
            return;
        };

        match key.place() {
            ScopePlace::Overlay { tree, .. } => {
                let tree = ScopeKey::named(&ScopePlace::Tree(tree));
                if let Some(overlays) = self.overlays.get_mut(&tree) {
                    overlays.remove(key);
                }
            }
            ScopePlace::Product { .. } | ScopePlace::Tree(_) => {}
        }
        if let Some(owned) = self.owned.get_mut(head.owner()) {
            owned.remove(key);
        }
        match head.state() {
            ScopeState::Dead { at } => self.dead.remove(at, key),
            ScopeState::Alive | ScopeState::Purged { .. } => {}
        }
    }

    pub fn head(&self, key: &ScopeKey) -> Option<&ScopeHead> {
        self.heads.get(key)
    }

    pub fn holds_owned(&self, owner: &AccountId) -> bool {
        self.owned.get(owner).is_some_and(|owned| !owned.is_empty())
    }

    // Every scope the account owns, in ascending key order.
    pub fn find_owned(&self, owner: &AccountId) -> Vec<ScopeHead> {
        let owned: Vec<ScopeKey> = self.owned.get(owner).into_iter().flatten().cloned().collect();
        self.find(&owned)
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

    // The dead scopes that keep their rows, by when they died.
    pub fn dead(&self) -> &DatedKeys<ScopeKey> {
        &self.dead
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
        for scope in batch.erased_scopes() {
            self.remove(scope);
        }
    }
}

// A write transaction's scopes: the snapshot, and the scopes its lock passes inserted.
pub struct MemoryScopes<'t> {
    table: &'t ScopeTable,
    early: &'t mut EarlyWrites,
}

impl<'t> MemoryScopes<'t> {
    pub fn new(table: &'t ScopeTable, early: &'t mut EarlyWrites) -> Self {
        Self { table, early }
    }

    // A head as this transaction sees it: stored, or inserted by one of its lock passes.
    pub fn head(&self, key: &ScopeKey) -> Option<&ScopeHead> {
        self.table.head(key).or_else(|| self.early.scopes().head(key))
    }

    // The account's alive overlays of its own trees, stored or lock-inserted, by key; no overlay outlives its tree.
    pub fn own_overlays(&self, owner: &AccountId) -> Vec<ScopeHead> {
        let stored = self.table.find_owned(owner);
        let inserted = self.early.scopes().find_owned(owner);

        let mut overlays: Vec<ScopeHead> = stored
            .into_iter()
            .chain(inserted)
            .filter(|head| head.is_alive())
            .filter(|head| match head.key().place() {
                ScopePlace::Overlay { tree, .. } => {
                    let tree = self.head(&ScopeKey::tree(&tree));
                    tree.is_some_and(|tree| tree.owner() == owner)
                }
                ScopePlace::Product { .. } | ScopePlace::Tree(_) => false,
            })
            .collect();
        overlays.sort_by(|left, right| left.key().cmp(right.key()));
        overlays
    }

    // The overlays stored and those this transaction's lock passes inserted, as one key order.
    pub fn governed(&self, trees: &[ScopeKey]) -> Vec<ScopeHead> {
        let stored = self.table.find_governed(trees);
        let inserted = self.early.scopes().find_governed(trees);

        let mut governed: Vec<ScopeHead> = stored.into_iter().chain(inserted).collect();
        governed.sort_by(|left, right| left.key().cmp(right.key()));
        governed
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
                held.push(HeldScope::new(head.clone(), lock.mode(), false));
                continue;
            }

            let Some(created) = lock.created() else {
                continue;
            };
            self.early.insert_scope(created.clone());
            held.push(HeldScope::new(created.clone(), lock.mode(), true));
        }

        ready(Ok(held))
    }

    fn lock_governed(
        &mut self,
        trees: &[Writable],
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send {
        let trees: Vec<ScopeKey> = trees.iter().map(|tree| tree.scope().clone()).collect();
        ready(Ok(self.governed(&trees)))
    }

    fn find_owned(
        &mut self,
        owner: &AccountId,
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send {
        ready(Ok(self.table.find_owned(owner)))
    }

    fn lock_with_overlays(
        &mut self,
        scope: &ScopeKey,
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send {
        let Some(head) = self.head(scope).cloned() else {
            return ready(Ok(Vec::new()));
        };

        let mut held = vec![head];
        match scope.place() {
            ScopePlace::Tree(_) => held.extend(self.governed(std::slice::from_ref(scope))),
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => {}
        }
        ready(Ok(held))
    }

    fn find_dead_before(
        &mut self,
        after: Option<&Dated<ScopeKey>>,
        before: EpochMs,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Dated<ScopeKey>>, StoreFault>> + Send {
        ready(Ok(self.table.dead().find(after, before, limit)))
    }
}

// A scope's last-written rows by type and id, and the feeds and indexes that let a read walk only its answer.
#[derive(Clone, Default)]
pub struct ScopeRows {
    by_type: BTreeMap<TypeId, BTreeMap<RecordId, RowWrite>>,
    live: BTreeMap<Seq, BTreeSet<RecordKey>>,
    boot: BTreeMap<Seq, BTreeSet<RecordKey>>,
    visible: BTreeMap<TypeId, BTreeMap<RecordId, EpochMs>>,
    children: BTreeMap<TypeId, BTreeMap<RecordId, BTreeSet<RecordId>>>,
    refs: BTreeMap<TypeId, BTreeMap<(FieldId, RecordId), BTreeSet<RecordId>>>,
    alive: BTreeSet<RecordKey>,
}

impl ScopeRows {
    // A row takes its place in each feed and index its write puts it in, leaving the places its earlier write held.
    pub fn insert(&mut self, write: RowWrite) {
        let row = write.stored_row();
        let key = row.address().key().clone();
        let typed = self.by_type.entry(key.type_id()).or_default();

        if let Some(earlier) = typed.get(key.id()) {
            let earlier_seq = earlier.stored_row().seq();
            for feed in [&mut self.live, &mut self.boot] {
                let Some(at_seq) = feed.get_mut(&earlier_seq) else {
                    continue;
                };
                at_seq.remove(&key);
                if at_seq.is_empty() {
                    feed.remove(&earlier_seq);
                }
            }

            if let Some(parent) = earlier.parent() {
                let by_parent = self.children.entry(key.type_id()).or_default();
                let siblings = by_parent.entry(parent.clone()).or_default();
                siblings.remove(key.id());
                if siblings.is_empty() {
                    by_parent.remove(parent);
                }
            }

            if !earlier.refs().is_empty() {
                let by_ref = self.refs.entry(key.type_id()).or_default();
                for (field, named) in earlier.refs() {
                    let place = (*field, named.clone());
                    let referrers = by_ref.entry(place.clone()).or_default();
                    referrers.remove(key.id());
                    if referrers.is_empty() {
                        by_ref.remove(&place);
                    }
                }
                if by_ref.is_empty() {
                    self.refs.remove(&key.type_id());
                }
            }
        }

        for (feed, index) in [(Feed::Live, &mut self.live), (Feed::Boot, &mut self.boot)] {
            if feed.keeps(row) {
                index.entry(row.seq()).or_default().insert(key.clone());
            }
        }

        let visible = self.visible.entry(key.type_id()).or_default();
        match (write.visible(), row.state()) {
            (true, RowState::Present { ru, .. }) => {
                visible.insert(key.id().clone(), *ru);
            }
            (false, RowState::Present { .. }) | (_, RowState::Dead { .. } | RowState::Spent) => {
                visible.remove(key.id());
            }
        }
        if visible.is_empty() {
            self.visible.remove(&key.type_id());
        }

        if let Some(parent) = write.parent() {
            let by_parent = self.children.entry(key.type_id()).or_default();
            by_parent.entry(parent.clone()).or_default().insert(key.id().clone());
        }

        if !write.refs().is_empty() {
            let by_ref = self.refs.entry(key.type_id()).or_default();
            for (field, named) in write.refs() {
                by_ref.entry((*field, named.clone())).or_default().insert(key.id().clone());
            }
        }

        match row.state() {
            RowState::Present { .. } => self.alive.insert(key.clone()),
            RowState::Dead { .. } | RowState::Spent => self.alive.remove(&key),
        };

        typed.insert(key.id().clone(), write);
    }

    // Every alive row, by type and then by the bytes of its id.
    pub fn find_alive(&self) -> Vec<StoredRow> {
        self.alive.iter().filter_map(|key| self.row(key)).cloned().collect()
    }

    // The child type's rows whose parent field, a ref to the parent's type, names it; in id order.
    pub fn find_children(&self, parent: &RecordKey, child_type: TypeId) -> Vec<StoredRow> {
        let Some(typed) = self.by_type.get(&child_type) else {
            return Vec::new();
        };

        let ids = self.children.get(&child_type).and_then(|by_parent| by_parent.get(parent.id()));
        ids.into_iter()
            .flatten()
            .filter_map(|id| typed.get(id))
            .map(RowWrite::stored_row)
            .filter(|row| {
                let target = row.type_decl().parent().and_then(FieldDecl::target);
                target == Some(parent.type_id())
            })
            .cloned()
            .collect()
    }

    // The field's type's alive rows whose field names one of the ids; in id order.
    pub fn find_by_ref(&self, field: &FieldDecl, ids: &[RecordId]) -> Vec<StoredRow> {
        let Some(typed) = self.by_type.get(&field.owner()) else {
            return Vec::new();
        };
        let Some(by_ref) = self.refs.get(&field.owner()) else {
            return Vec::new();
        };

        let found_ids: BTreeSet<&RecordId> = ids
            .iter()
            .filter_map(|named| by_ref.get(&(field.id(), named.clone())))
            .flatten()
            .collect();
        found_ids
            .into_iter()
            .filter_map(|id| typed.get(id))
            .map(RowWrite::stored_row)
            .cloned()
            .collect()
    }

    pub fn row(&self, key: &RecordKey) -> Option<&StoredRow> {
        let write = self.by_type.get(&key.type_id())?.get(key.id())?;
        Some(write.stored_row())
    }

    // Every row as last written, by type and then by the bytes of its id.
    pub fn all(&self) -> impl Iterator<Item = &RowWrite> {
        self.by_type.values().flat_map(BTreeMap::values)
    }

    pub fn find_by_type(&self, type_id: TypeId) -> Vec<StoredRow> {
        let typed = self.by_type.get(&type_id).into_iter().flat_map(BTreeMap::values);
        typed.map(|write| write.stored_row().clone()).collect()
    }

    // The serials the type's rows hold as peers, as their writes named them.
    pub fn peer_serials(&self, type_id: TypeId) -> impl Iterator<Item = &PeerSerial> {
        let typed = self.by_type.get(&type_id).into_iter().flat_map(BTreeMap::values);
        typed.flat_map(RowWrite::peer_serials)
    }

    // The feed's rows after the mark through `through`, while the page takes; none past `through`.
    pub fn page(
        &self,
        after: Option<&FeedMark>,
        through: ops::Bound<Seq>,
        feed: Feed,
        budget: ByteCount,
    ) -> FeedPage {
        let index = match feed {
            Feed::Live => &self.live,
            Feed::Boot => &self.boot,
        };
        let from = match after {
            None => ops::Bound::Unbounded,
            Some(mark) if mark.key().is_some() => ops::Bound::Included(mark.seq()),
            Some(mark) => ops::Bound::Excluded(mark.seq()),
        };
        let up_to_through = (ops::Bound::Unbounded, through);
        let in_range = index.range((from, ops::Bound::Unbounded));
        let mut page = FeedPageBuilder::new(budget);
        let mut last_key = None;
        'scan: for (seq, keys) in in_range.take_while(|(seq, _)| up_to_through.contains(*seq)) {
            let within = match after.and_then(FeedMark::key) {
                Some(key) if after.map(FeedMark::seq) == Some(*seq) => ops::Bound::Excluded(key),
                Some(_) | None => ops::Bound::Unbounded,
            };

            for key in keys.range::<RecordKey, _>((within, ops::Bound::Unbounded)) {
                let Some(row) = self.row(key) else {
                    unreachable!("a feed holds the keys of its scope's rows");
                };
                if !page.offer(row.seq(), row.wire().as_str()) {
                    break 'scan;
                }
                last_key = Some(key);
            }
        }

        page.finish(last_key.cloned())
    }

    // The rows a boot keeps through `through`.
    pub fn count_boot(&self, through: Seq) -> u64 {
        let kept = self.boot.range(..=through).flat_map(|(_, keys)| keys);
        kept.fold(0, |count, _| count + 1)
    }

    // Whether any of the types holds a visible row.
    pub fn holds_visible(&self, types: &[TypeId]) -> bool {
        types.iter().any(|type_id| self.visible.contains_key(type_id))
    }

    // The type's visible rows: how many, and the greatest ru among them.
    pub fn tally_visible(&self, type_id: TypeId) -> Tally {
        let Some(visible) = self.visible.get(&type_id) else {
            return Tally::default();
        };
        let count = visible.values().fold(0, |count, _| count + 1);
        Tally::new(count, visible.values().max().copied())
    }
}

// Every row of every scope, present, dead and spent, and where each global id is held.
#[derive(Clone, Default)]
pub struct RowTable {
    scopes: BTreeMap<ScopeKey, ScopeRows>,
    holders: BTreeMap<RecordKey, BTreeSet<ScopeKey>>,
}

impl RowTable {
    // Every row as last written, by scope, then by type and the bytes of its id.
    pub fn all(&self) -> impl Iterator<Item = &RowWrite> {
        self.scopes.values().flat_map(ScopeRows::all)
    }

    pub fn insert(&mut self, write: RowWrite) {
        let scope = write.stored_row().address().scope().clone();
        let key = write.stored_row().address().key().clone();

        self.scopes.entry(scope.clone()).or_default().insert(write);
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

    // The rows at these addresses, each once, in address order.
    pub fn find_all(&self, rows: &[RowAddress]) -> Vec<StoredRow> {
        let wanted: BTreeSet<&RowAddress> = rows.iter().collect();
        wanted.into_iter().filter_map(|row| self.find(row)).cloned().collect()
    }

    // Each group's greatest serial among the peer serials of its scope's rows of its type.
    pub fn find_max_serials(&self, groups: &[SerialGroup]) -> BTreeMap<SerialGroup, Serial> {
        let mut greatest = BTreeMap::new();
        for group in groups {
            let Some(rows) = self.scopes.get(group.scope()) else {
                continue;
            };

            for peer in rows.peer_serials(group.type_id()) {
                if peer.field() != group.field() || peer.next() != group.next() {
                    continue;
                }

                let max = greatest.entry(group.clone()).or_insert(peer.serial());
                *max = peer.serial().max(*max);
            }
        }
        greatest
    }

    // Each parent's children of the type in the parent's scope, by parent and then by id.
    pub fn find_children(&self, parents: &[RowAddress], child_type: TypeId) -> Vec<StoredRow> {
        let wanted: BTreeSet<&RowAddress> = parents.iter().collect();
        wanted
            .into_iter()
            .filter_map(|parent| {
                let rows = self.scopes.get(parent.scope())?;
                Some(rows.find_children(parent.key(), child_type))
            })
            .flatten()
            .collect()
    }

    pub fn find_alive(&self, scope: &ScopeKey) -> Vec<StoredRow> {
        self.scopes.get(scope).map_or_else(Vec::new, ScopeRows::find_alive)
    }

    pub fn find_by_ref(
        &self,
        scope: &ScopeKey,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> Vec<StoredRow> {
        let rows = self.scopes.get(scope);
        rows.map(|rows| rows.find_by_ref(field, ids)).unwrap_or_default()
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
        budget: ByteCount,
    ) -> FeedPage {
        let Some(rows) = self.scopes.get(scope) else {
            return FeedPageBuilder::new(budget).finish(None);
        };
        rows.page(after, through, feed, budget)
    }

    pub fn holds_visible(&self, scope: &ScopeKey, types: &[TypeId]) -> bool {
        let rows = self.scopes.get(scope);
        rows.is_some_and(|rows| rows.holds_visible(types))
    }

    pub fn tally_visible(&self, scope: &ScopeKey, type_id: TypeId) -> Tally {
        let rows = self.scopes.get(scope);
        rows.map(|rows| rows.tally_visible(type_id)).unwrap_or_default()
    }

    pub fn count_boot(&self, scope: &ScopeKey, through: Seq) -> u64 {
        let rows = self.scopes.get(scope);
        rows.map_or(0, |rows| rows.count_boot(through))
    }

    pub fn scope_keys(&self) -> impl Iterator<Item = &ScopeKey> {
        self.scopes.keys()
    }

    pub fn count(&self, scope: &ScopeKey) -> u64 {
        let rows = self.scopes.get(scope).into_iter().flat_map(ScopeRows::all);
        rows.fold(0, |count, _| count + 1)
    }

    // A purged scope's rows go, and its hold on each global id, before the batch puts its own.
    pub fn apply(&mut self, batch: &Batch) {
        for scope in batch.purges().keys() {
            let rows = self.scopes.remove(scope).unwrap_or_default();
            for write in rows.all() {
                let key = write.stored_row().address().key();
                let Some(holders) = self.holders.get_mut(key) else {
                    unreachable!("every stored row's scope holds its id");
                };
                holders.remove(scope);
                if holders.is_empty() {
                    self.holders.remove(key);
                }
            }
        }

        for write in batch.rows().values() {
            self.insert(write.clone());
        }
    }
}

// A write transaction's rows, each read beside the heads of its scopes as the transaction sees them.
pub struct MemoryRows<'t> {
    scopes: MemoryScopes<'t>,
    table: &'t RowTable,
}

impl<'t> MemoryRows<'t> {
    pub fn new(scopes: MemoryScopes<'t>, table: &'t RowTable) -> Self {
        Self { scopes, table }
    }

    // Rows found in one snapshot with the heads of the scopes they were asked for in.
    pub fn under_heads(&self, asked: &BTreeSet<&ScopeKey>, rows: Vec<StoredRow>) -> FoundRows {
        let heads = asked.iter().filter_map(|scope| self.scopes.head(scope)).cloned();
        FoundRows::new(asked, heads.collect(), rows)
    }
}

impl RowRepository for MemoryRows<'_> {
    fn find(
        &mut self,
        rows: &[RowAddress],
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send {
        let found = self.table.find_all(rows);
        let asked = rows.iter().map(RowAddress::scope).collect();

        ready(Ok(self.under_heads(&asked, found)))
    }

    // A transaction reads the snapshot it began on, which no other moves: nothing needs a lock.
    fn lock(
        &mut self,
        rows: &[RowAddress],
    ) -> impl Future<Output = Result<Vec<StoredRow>, StoreFault>> + Send {
        ready(Ok(self.table.find_all(rows)))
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
        let held = wanted.into_iter().flat_map(|key| self.table.find_key_holders(key)).collect();

        ready(Ok(held))
    }

    fn find_max_serials(
        &mut self,
        groups: &[SerialGroup],
    ) -> impl Future<Output = Result<BTreeMap<SerialGroup, Serial>, StoreFault>> + Send {
        ready(Ok(self.table.find_max_serials(groups)))
    }

    fn find_children(
        &mut self,
        parents: &[RowAddress],
        child_type: TypeId,
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send {
        let children = self.table.find_children(parents, child_type);
        let asked = parents.iter().map(RowAddress::scope).collect();

        ready(Ok(self.under_heads(&asked, children)))
    }

    fn find_alive(
        &mut self,
        scope: &ScopeKey,
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send {
        let alive = self.table.find_alive(scope);

        ready(Ok(self.under_heads(&BTreeSet::from([scope]), alive)))
    }

    fn find_by_ref(
        &mut self,
        scope: &ScopeKey,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send {
        let stored = self.table.find_by_ref(scope, field, ids);

        ready(Ok(self.under_heads(&BTreeSet::from([scope]), stored)))
    }

    fn find_by_type(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send {
        let typed = self.table.find_by_type(scope, type_id);

        ready(Ok(self.under_heads(&BTreeSet::from([scope]), typed)))
    }

    fn find_in_overlays(
        &mut self,
        owner: &AccountId,
        type_id: TypeId,
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send {
        let overlays = self.scopes.own_overlays(owner);
        let typed = overlays
            .iter()
            .flat_map(|overlay| self.table.find_by_type(overlay.key(), type_id))
            .collect();

        let asked = overlays.iter().map(ScopeHead::key).collect();
        ready(Ok(self.under_heads(&asked, typed)))
    }

    fn find_by_ref_in_overlays(
        &mut self,
        owner: &AccountId,
        trees: &[TreeId],
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send {
        let named_trees: BTreeSet<&TreeId> = trees.iter().collect();
        let overlays: Vec<ScopeHead> = self
            .scopes
            .own_overlays(owner)
            .into_iter()
            .filter(|overlay| {
                overlay.key().place().tree().is_some_and(|tree| named_trees.contains(tree))
            })
            .collect();
        let found: Vec<StoredRow> = overlays
            .iter()
            .flat_map(|overlay| self.table.find_by_ref(overlay.key(), field, ids))
            .collect();

        let answering: BTreeSet<ScopeKey> =
            found.iter().map(|row| row.address().scope().clone()).collect();
        let asked = answering.iter().collect();
        ready(Ok(self.under_heads(&asked, found)))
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

    // Every revision kept of the scope's texts.
    pub fn find_by_scope<'t>(&'t self, scope: &'t ScopeKey) -> impl Iterator<Item = &'t Revision> {
        self.revisions
            .values()
            .filter(move |revision| revision.key().field().row().scope() == scope)
    }

    pub fn all(&self) -> impl Iterator<Item = &Revision> {
        self.revisions.values()
    }

    pub fn count(&self, scope: &ScopeKey) -> u64 {
        self.find_by_scope(scope).fold(0, |count, _| count + 1)
    }

    pub fn apply(&mut self, batch: &Batch) {
        self.revisions.retain(|key, _| !batch.purges().contains_key(key.field().row().scope()));

        for (key, write) in batch.revisions() {
            match write {
                TableWrite::Put(revision) => self.insert(revision.clone()),
                TableWrite::Delete => {
                    self.revisions.remove(key);
                }
            }
        }

        for field in batch.forgotten_texts() {
            let forgotten: Vec<RevisionKey> =
                self.find_by_field(field).map(Revision::key).cloned().collect();
            for key in forgotten {
                self.revisions.remove(&key);
            }
        }

        let past = match batch.revision_prune() {
            Some(prune) => self.find_past(prune),
            None => Vec::new(),
        };
        for key in past {
            self.revisions.remove(&key);
        }
    }

    // What a prune removes of the revisions as they stand, its batch's own among them.
    pub fn find_past(&self, prune: &RevisionPrune) -> Vec<RevisionKey> {
        let mut past = Vec::new();
        match prune {
            RevisionPrune::Latest(latest_by_field) => {
                for (field, latest) in latest_by_field {
                    let kept: Vec<&Revision> = self.find_by_field(field).collect();
                    let past_latest = kept.len().saturating_sub(*latest);
                    let oldest = kept.into_iter().take(past_latest);
                    past.extend(oldest.map(|revision| revision.key().clone()));
                }
            }
            RevisionPrune::Within(prune) => {
                for scope in prune.scopes() {
                    let kept = self.find_by_scope(scope).map(WeighedRevision::new).collect();
                    past.extend(prune.find_past(&kept));
                }
            }
        }
        past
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

// The keys of a table's entries by when their retention began, for a sweep to find.
#[derive(Clone)]
pub struct DatedKeys<K>(BTreeSet<Dated<K>>);

impl<K> Default for DatedKeys<K> {
    fn default() -> Self {
        Self(BTreeSet::new())
    }
}

impl<K: Clone + Ord> DatedKeys<K> {
    pub fn insert(&mut self, since: EpochMs, key: &K) {
        self.0.insert(Dated::new(since, key.clone()));
    }

    pub fn remove(&mut self, since: EpochMs, key: &K) {
        self.0.remove(&Dated::new(since, key.clone()));
    }

    // At most `limit` from before this time, the oldest first and those after the given one alone.
    pub fn find(&self, after: Option<&Dated<K>>, before: EpochMs, limit: usize) -> Vec<Dated<K>> {
        let start = after.map_or(ops::Bound::Unbounded, ops::Bound::Excluded);
        let next = self.0.range((start, ops::Bound::Unbounded));
        next.take_while(|dated| dated.since() < before).take(limit).cloned().collect()
    }
}

// The replicas by id, and by when each was last seen.
#[derive(Clone, Default)]
pub struct ReplicaTable {
    replicas: BTreeMap<ReplicaId, Replica>,
    seen: DatedKeys<ReplicaId>,
}

impl ReplicaTable {
    pub fn insert(&mut self, replica: Replica) {
        self.remove(replica.id());
        self.seen.insert(replica.last_seen(), replica.id());
        self.replicas.insert(*replica.id(), replica);
    }

    pub fn remove(&mut self, id: &ReplicaId) {
        if let Some(removed) = self.replicas.remove(id) {
            self.seen.remove(removed.last_seen(), id);
        }
    }

    pub fn seen(&self) -> &DatedKeys<ReplicaId> {
        &self.seen
    }

    pub fn replica(&self, id: &ReplicaId) -> Option<&Replica> {
        self.replicas.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Replica> {
        self.replicas.values()
    }

    pub fn holds_owned(&self, account: &AccountId) -> bool {
        self.replicas.values().any(|replica| replica.account() == account)
    }

    pub fn apply(&mut self, batch: &Batch) {
        for (id, write) in batch.replicas() {
            match write {
                TableWrite::Put(replica) => self.insert(replica.clone()),
                TableWrite::Delete => self.remove(id),
            }
        }
    }
}

// A write transaction's replicas: the snapshot, and the replicas its binds inserted or dated.
pub struct MemoryReplicas<'t> {
    table: &'t ReplicaTable,
    early: &'t mut EarlyWrites,
}

impl<'t> MemoryReplicas<'t> {
    pub fn new(table: &'t ReplicaTable, early: &'t mut EarlyWrites) -> Self {
        Self { table, early }
    }

    // A replica as this transaction sees it: as its last bind left it, or as stored.
    pub fn replica(&self, id: &ReplicaId) -> Option<&Replica> {
        self.early.replicas().get(id).or_else(|| self.table.replica(id))
    }
}

impl ReplicaRepository for MemoryReplicas<'_> {
    fn bind(
        &mut self,
        replica: &ReplicaId,
        account: &AccountId,
        now: EpochMs,
    ) -> impl Future<Output = Result<Bound, StoreFault>> + Send {
        let Some(stored) = self.replica(replica).cloned() else {
            let inserted = Replica::new(*replica, account.clone(), now);
            self.early.put_replica(inserted.clone());
            return ready(Ok(Bound::new(inserted, true)));
        };
        let seen = stored.clone().seen(now);
        if stored.account() != account || seen == stored {
            return ready(Ok(Bound::new(stored, false)));
        }

        self.early.put_replica(seen.clone());
        ready(Ok(Bound::new(seen, false)))
    }

    fn lock(
        &mut self,
        replica: &ReplicaId,
    ) -> impl Future<Output = Result<Option<Replica>, StoreFault>> + Send {
        ready(Ok(self.replica(replica).cloned()))
    }

    fn find_seen_before(
        &mut self,
        after: Option<&Dated<ReplicaId>>,
        before: EpochMs,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Dated<ReplicaId>>, StoreFault>> + Send {
        ready(Ok(self.table.seen().find(after, before, limit)))
    }

    fn lock_all(
        &mut self,
        replicas: &[ReplicaId],
    ) -> impl Future<Output = Result<Vec<Replica>, StoreFault>> + Send {
        let wanted: BTreeSet<&ReplicaId> = replicas.iter().collect();
        let held = wanted.into_iter().filter_map(|id| self.replica(id)).cloned().collect();

        ready(Ok(held))
    }

    fn lock_owned(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Vec<ReplicaId>, StoreFault>> + Send {
        let stored = self.table.all().map(Replica::id);
        let bound = self.early.replicas().keys().chain(stored).copied().collect::<BTreeSet<_>>();
        let owned = bound
            .into_iter()
            .filter(|id| self.replica(id).is_some_and(|replica| replica.account() == account));

        ready(Ok(owned.collect()))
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

    // The keys of the replica's results through this intent, by n.
    pub fn keys_through(
        &self,
        replica: &ReplicaId,
        through: IntentNumber,
    ) -> impl Iterator<Item = ResultKey> {
        let first = ResultKey::new(*replica, IntentNumber::ZERO);
        let last = ResultKey::new(*replica, through);
        self.results.range(first..=last).map(|(key, _)| *key)
    }

    pub fn count(&self, replica: &ReplicaId) -> u64 {
        self.keys_through(replica, IntentNumber::LAST).fold(0, |count, _| count + 1)
    }

    // A replica's write prunes its results through the mark, then puts its own.
    pub fn apply(&mut self, batch: &Batch) {
        for (replica, write) in batch.results() {
            if let Some(through) = write.pruned_through() {
                let pruned: Vec<ResultKey> = self.keys_through(replica, through).collect();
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

// The requests by key, and by when each started.
#[derive(Clone, Default)]
pub struct RequestTable {
    requests: BTreeMap<RequestKey, Request>,
    started: DatedKeys<RequestKey>,
}

impl RequestTable {
    pub fn insert(&mut self, request: Request) {
        self.remove(request.key());
        self.started.insert(request.started_at(), request.key());
        self.requests.insert(request.key().clone(), request);
    }

    pub fn remove(&mut self, key: &RequestKey) {
        if let Some(removed) = self.requests.remove(key) {
            self.started.remove(removed.started_at(), key);
        }
    }

    pub fn all(&self) -> impl Iterator<Item = &Request> {
        self.requests.values()
    }

    pub fn holds_owned(&self, account: &AccountId) -> bool {
        self.requests.keys().any(|key| key.account() == account)
    }

    pub fn apply(&mut self, batch: &Batch) {
        for (key, write) in batch.requests() {
            match write {
                TableWrite::Put(request) => self.insert(request.clone()),
                TableWrite::Delete => self.remove(key),
            }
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

    fn find_started_before(
        &mut self,
        after: Option<&Dated<RequestKey>>,
        before: EpochMs,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Dated<RequestKey>>, StoreFault>> + Send {
        ready(Ok(self.started.find(after, before, limit)))
    }

    fn lock_started(
        &mut self,
        keys: &[RequestKey],
    ) -> impl Future<Output = Result<BTreeMap<RequestKey, EpochMs>, StoreFault>> + Send {
        let held = keys.iter().filter_map(|key| self.requests.get(key));
        let started = held.map(|request| (request.key().clone(), request.started_at()));

        ready(Ok(started.collect()))
    }

    fn lock_owned(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Vec<RequestKey>, StoreFault>> + Send {
        let owned = self.requests.keys().filter(|key| key.account() == account);

        ready(Ok(owned.cloned().collect()))
    }
}

// Commits serialize writers, so the lock takes nothing: an erasure's commit makes any overlapping account write lose.
impl AccountRepository for &AccountTable {
    fn lock(&mut self, _: &AccountId) -> impl Future<Output = Result<(), StoreFault>> + Send {
        ready(Ok(()))
    }

    fn find(
        &mut self,
        ids: &[AccountId],
    ) -> impl Future<Output = Result<Vec<Account>, StoreFault>> + Send {
        ready(Ok(AccountTable::find(self, ids)))
    }
}

#[cfg(test)]
mod tests {
    use std::slice;

    use sync_core::declarations::registry::Registry;
    use sync_core::id::ScopeRef;
    use sync_core::json::Json;
    use sync_core::row::Row;

    use super::*;
    use crate::state::{KeptSection, ServerState};

    #[test]
    fn a_boot_and_a_hello_walk_only_the_rows_they_answer_with_however_many_dead_and_spent_rows_lie_between()
     {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Arc::new(Registry::load(&Json::parse(document).unwrap()).unwrap());
        let board = registry.type_decl("board").unwrap().id();
        let card = registry.type_decl("card").unwrap().id();

        let spent_cards: Vec<String> = (2..=101)
            .map(|seq| {
                format!(
                    r#"{{"t": "card", "id": "card{seq:04}", "born": "1000:0:r_aaaaaaaaaaaa",
                        "lifeStamp": "2000:0:r_aaaaaaaaaaaa", "seq": {seq}}}"#
                )
            })
            .collect();
        let dead_boards: Vec<String> = (102..=201)
            .map(|seq| {
                format!(
                    r#"{{"t": "board", "id": "b_{seq:08x}", "life": ["dead", "3000:0:r_aaaaaaaaaaaa"],
                        "born": "1000:0:r_aaaaaaaaaaaa", "seq": {seq}, "rc": 1000, "ru": 3000}}"#
                )
            })
            .collect();
        let state = format!(
            r#"{{"epoch": "Epoch one", "clock": {{"ms": 0, "counter": 0}}, "accounts": {{"John Doe": {{"name": "John Doe"}}}},
                "scopes": {{"acct:John Doe/probe": {{"kind": "product", "owner": "John Doe", "state": "alive", "seq": 202,
                    "counters": {{"card": 101}}, "digest": "00000000000000000000000000000000000000000000000000000000000000aa"}}}},
                "rows": {{"acct:John Doe/probe": [
                    {{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                        "f": {{"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}}, "seq": 1, "rc": 1000, "ru": 1000}},
                    {{"t": "board", "id": "b_00000001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                        "born": "2000:0:r_aaaaaaaaaaaa", "seq": 202, "rc": 2000, "ru": 2000}},
                    {}]}},
                "spent": {{"acct:John Doe/probe": [{}]}}}}"#,
            dead_boards.join(","),
            spent_cards.join(",")
        );
        let state = Json::parse(state.as_bytes()).unwrap();
        let seeded = ServerState::<KeptSection>::seeded(&state, Arc::clone(&registry)).unwrap();
        let scope = ScopeKey::parse("acct:John Doe/probe").unwrap();

        let tables = seeded.store().snapshot().unwrap();
        let mut rows = tables.rows().scope(&scope).unwrap().clone();
        let walked = |rows: &ScopeRows| {
            let boot = rows.boot.values().map(BTreeSet::len).sum::<usize>();
            let visible: Vec<(TypeId, usize)> =
                rows.visible.iter().map(|(type_id, ids)| (*type_id, ids.len())).collect();
            let live = rows.live.values().map(BTreeSet::len).sum::<usize>();
            (boot, visible, live)
        };
        let answered = |rows: &ScopeRows, as_of: u64| {
            (
                rows.count_boot(Seq::new(as_of).unwrap()),
                rows.tally_visible(card),
                rows.holds_visible(&[board]),
            )
        };

        let seeded_walks = walked(&rows);
        let seeded_answers = answered(&rows, 202);

        let dead_board = Json::parse(
            br#"{"t": "board", "id": "b_00000001", "life": ["dead", "4000:0:r_aaaaaaaaaaaa"],
                "born": "2000:0:r_aaaaaaaaaaaa", "seq": 203, "rc": 2000, "ru": 4000}"#,
        )
        .unwrap();
        let dead_board = Row::decode(&registry, &dead_board).unwrap();
        rows.insert(RowWrite::new(scope, &dead_board));

        let one_card = Tally::new(1, EpochMs::new(1000));
        assert_eq!(seeded_walks, (2, vec![(board, 1), (card, 1)], 202));
        assert_eq!(seeded_answers, (2, one_card, true));
        assert_eq!(walked(&rows), (1, vec![(card, 1)], 202));
        assert_eq!(answered(&rows, 203), (1, one_card, false));
    }

    #[test]
    fn a_child_moved_to_another_parent_leaves_the_first_and_a_dead_child_numbers_no_peer() {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "run", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^[a-z0-9]{8}$", "mint": {"prefix": "", "alphabet": "abcdefgh", "length": 8},
                     "life": true, "revivable": false, "deadRows": "spent", "origins": ["replica"], "fields": {}},
                    {"type": "lap", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^[a-z0-9]{8}$", "mint": {"prefix": "", "alphabet": "abcdefgh", "length": 8},
                     "life": true, "revivable": true, "deadRows": "keep", "origins": ["replica"],
                     "fields": {
                        "runId": {"kind": "const", "writer": "client", "ref": "run", "parent": true},
                        "no": {"kind": "serial", "writer": "server", "serialNext": ["runId"]}
                     }}
                ]
            }"#,
        )
        .unwrap();
        let registry = Registry::load(&document).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let scope = ScopeKey::new(&ScopeRef::new("self/p").unwrap(), Some(&john)).unwrap();
        let lap = |id: &str, run: &str, life: &str, no: u64| {
            let wire = format!(
                r#"{{"t": "lap", "id": "{id}", "born": "1000:0:r_aaaaaaaaaaaa",
                    "life": ["{life}", "2000:0:r_aaaaaaaaaaaa"],
                    "f": {{"runId": ["{run}", "1000:0:r_aaaaaaaaaaaa"]}}, "v": {{"no": {no}}},
                    "seq": {no}, "rc": 1000, "ru": 2000}}"#
            );
            let row = Row::decode(&registry, &Json::parse(wire.as_bytes()).unwrap()).unwrap();
            RowWrite::new(scope.clone(), &row)
        };

        let mut rows = RowTable::default();
        rows.insert(lap("aaaaaaaa", "runaaaaa", "alive", 1));
        rows.insert(lap("bbbbbbbb", "runaaaaa", "dead", 5));
        rows.insert(lap("cccccccc", "runaaaaa", "alive", 6));
        rows.insert(lap("cccccccc", "runbbbbb", "alive", 7));

        let run_type = registry.type_decl("run").unwrap().id();
        let lap_type = registry.type_decl("lap").unwrap();
        let run_id = |id: &str| RecordId::new(&Json::String(id.into())).unwrap();
        let run = |id: &str| RowAddress::new(scope.clone(), RecordKey::new(run_type, run_id(id)));
        let lap_named_as_the_run = RowAddress::new(
            scope.clone(),
            RecordKey::new(lap_type.id(), run_id("runaaaaa")),
        );
        let children = |parent: RowAddress| {
            let found = rows.find_children(&[parent], lap_type.id());
            let ids = found.iter().map(|row| row.address().key().id().canonical().as_str());
            ids.map(str::to_string).collect::<Vec<String>>()
        };
        let under_the_first_run = children(run("runaaaaa"));
        let under_the_second_run = children(run("runbbbbb"));
        let under_a_lap = children(lap_named_as_the_run);

        let new_lap = lap("dddddddd", "runaaaaa", "alive", 1);
        let new_lap = new_lap.stored_row().row().unwrap().unwrap();
        let serial = lap_type.field("no").unwrap();
        let group = SerialGroup::new(scope, new_lap.record(), serial);
        let greatest = rows.find_max_serials(slice::from_ref(&group));

        assert_eq!(under_the_first_run, [r#""aaaaaaaa""#, r#""bbbbbbbb""#]);
        assert_eq!(under_the_second_run, [r#""cccccccc""#]);
        assert_eq!(under_a_lap, Vec::<String>::new());
        assert_eq!(greatest, BTreeMap::from([(group, Serial::new(1).unwrap())]));
    }

    #[test]
    fn a_read_by_ref_walks_only_the_alive_rows_naming_its_ids_beside_ten_thousand_and_a_moved_cleared_or_dead_ref_leaves_its_place()
     {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "list", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^l[0-9]{4}$", "mint": {"prefix": "l", "alphabet": "0123456789", "length": 4},
                     "life": true, "revivable": false, "deadRows": "spent", "origins": ["replica"], "fields": {}},
                    {"type": "task", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^t[0-9]{5}$", "mint": {"prefix": "t", "alphabet": "0123456789", "length": 5},
                     "life": true, "revivable": true, "deadRows": "keep", "origins": ["replica"],
                     "fields": {
                        "listId": {"kind": "const", "writer": "client", "ref": "list", "parent": true},
                        "movedTo": {"kind": "lww", "writer": "client", "ref": "list",
                                    "domain": {"type": "string", "nullable": true}}
                     }}
                ]
            }"#,
        )
        .unwrap();
        let registry = Registry::load(&document).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let scope = ScopeKey::new(&ScopeRef::new("self/p").unwrap(), Some(&john)).unwrap();
        let task = |n: u64, moved_to: &str, life: &str| {
            let wire = format!(
                r#"{{"t": "task", "id": "t{n:05}", "born": "1000:0:r_aaaaaaaaaaaa",
                    "life": ["{life}", "2000:0:r_aaaaaaaaaaaa"],
                    "f": {{"listId": ["l0000", "1000:0:r_aaaaaaaaaaaa"],
                           "movedTo": [{moved_to}, "2000:0:r_aaaaaaaaaaaa"]}},
                    "seq": {n}, "rc": 1000, "ru": 2000}}"#
            );
            let row = Row::decode(&registry, &Json::parse(wire.as_bytes()).unwrap()).unwrap();
            RowWrite::new(scope.clone(), &row)
        };

        let mut rows = ScopeRows::default();
        for n in 1..=10_000 {
            rows.insert(task(n, &format!(r#""l{:04}""#, n % 1000), "alive"));
        }

        rows.insert(task(1007, r#""l0009""#, "alive"));
        rows.insert(task(2007, "null", "alive"));
        rows.insert(task(3007, r#""l0007""#, "dead"));

        let list = br#"{"t": "list", "id": "l0007", "born": "1000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "seq": 10001, "rc": 1000, "ru": 1000}"#;
        let list = Row::decode(&registry, &Json::parse(list).unwrap()).unwrap();
        rows.insert(RowWrite::new(scope.clone(), &list));

        let task_type = registry.type_decl("task").unwrap();
        let moved_to = task_type.field("movedTo").unwrap();
        let list_id = |id: &str| RecordId::new(&Json::String(id.into())).unwrap();
        let asked = [list_id("l0007"), list_id("l0008")];

        let walked: usize = asked
            .iter()
            .filter_map(|named| rows.refs[&task_type.id()].get(&(moved_to.id(), named.clone())))
            .map(BTreeSet::len)
            .sum();
        let found = rows.find_by_ref(moved_to, &asked);
        let found: Vec<&str> =
            found.iter().map(|row| row.address().key().id().canonical().as_str()).collect();
        let indexed_types: Vec<&TypeId> = rows.refs.keys().collect();

        let moved_away = [r#""t01007""#, r#""t02007""#, r#""t03007""#];
        let expected_ids: Vec<String> = (1..=10_000)
            .filter(|n| n % 1000 == 7 || n % 1000 == 8)
            .map(|n| format!(r#""t{n:05}""#))
            .filter(|id| !moved_away.contains(&id.as_str()))
            .collect();
        assert_eq!(walked, 17);
        assert_eq!(found, expected_ids);
        assert_eq!(indexed_types, [&task_type.id()]);
    }
}
