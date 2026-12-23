use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::future::Future;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::identity::{IdSpace, IdentityKind};
use sync_core::declarations::registry::{FindableRef, Registry};
use sync_core::declarations::types::{DeadRows, ScopeKind, TypeDecl};
use sync_core::digest::{Digest, PayloadDigest, RowHash};
use sync_core::errors::IdError;
use sync_core::id::{
    AccountId, AccountName, FieldId, ProductName, RecordId, RecordKey, ReplicaId, RequestId,
    ScopeKey, ScopePlace, TreeId, TypeId,
};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::limits::{ByteCount, LAST_SEEN_STEP, REQUEST_LEASE};
use sync_core::number::Number;
use sync_core::record::{PeerSerial, Record};
use sync_core::row::Row;
use sync_core::seq::{FenceOrder, IntentNumber, NameOrder, Seq, Serial};
use sync_core::stamp::ServerStamp;

use crate::access::{Readable, Reader, Writable};
use crate::erasure::ClosedAccount;
use crate::errors::{AdmitError, EpochError, FaultCause, OpenError, PositionError, StoreFault};
use crate::ports::clock::ClockFloor;
use crate::refusal::{Refusal, RefusalCode};
use crate::revisions::RevisionPrune;

// The engine's storage: an owned write from an admission's locks to its commit, or an owned read.
pub trait Store: Send + Sync + 'static {
    type ProductStorage: Send;
    type Write: WriteTransaction<ProductStorage = Self::ProductStorage>;
    type Read: ReadTransaction;

    // The registry its rows are read under: a type of another registry is a foreign one, of another load of it is not.
    fn registry(&self) -> &Arc<Registry>;

    // Holds the account whole to its end; refused transient under another epoch, and once an erasure committed.
    fn write(
        &self,
        account: &AccountId,
        epoch: &Epoch,
    ) -> impl Future<Output = Result<Self::Write, OpenError>> + Send;

    // A write of no account's, the sweeps' and an erasure's, each statement bounded by `SWEEP_TIMEOUT`.
    fn maintain(&self) -> impl Future<Output = Result<Self::Write, StoreFault>> + Send;

    fn read(&self) -> impl Future<Output = Result<Self::Read, StoreFault>> + Send;
}

// One repository per engine table, each taking every key at once, and the product's storage beside them.
pub trait WriteTransaction: Send {
    type ProductStorage: Send;
    type Accounts<'t>: AccountRepository
    where
        Self: 't;
    type Scopes<'t>: ScopeRepository
    where
        Self: 't;
    type Rows<'t>: RowRepository
    where
        Self: 't;
    type Revisions<'t>: RevisionRepository
    where
        Self: 't;
    type Replicas<'t>: ReplicaRepository
    where
        Self: 't;
    type Results<'t>: ResultRepository
    where
        Self: 't;
    type Requests<'t>: RequestRepository
    where
        Self: 't;
    type Fences<'t>: FenceRepository
    where
        Self: 't;

    fn accounts(&mut self) -> Self::Accounts<'_>;
    fn scopes(&mut self) -> Self::Scopes<'_>;
    fn rows(&mut self) -> Self::Rows<'_>;
    fn revisions(&mut self) -> Self::Revisions<'_>;
    fn replicas(&mut self) -> Self::Replicas<'_>;
    fn results(&mut self) -> Self::Results<'_>;
    fn requests(&mut self) -> Self::Requests<'_>;
    fn fences(&mut self) -> Self::Fences<'_>;

    // Whether the account's writes open, read under its key once `accounts().lock` holds it.
    fn find_account_state(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<AccountState, StoreFault>> + Send;

    // What the store holds of the account, as `ReadTransaction::find_footprint` reads it, with this transaction's writes.
    fn find_footprint(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Footprint, StoreFault>> + Send;

    // The product's own tables in this transaction, of a type that reaches none of the repositories above.
    fn product_storage(&mut self) -> &mut Self::ProductStorage;

    // Whether this transaction is the one sweeper until it ends; a silent or stalled one is ended, freeing the place.
    fn claim_sweep(&mut self) -> impl Future<Output = Result<bool, StoreFault>> + Send;

    // What the batch's dropped replicas and requests and purged scopes take with them, counted under their locks.
    fn count_removals(
        &mut self,
        batch: &Batch,
    ) -> impl Future<Output = Result<Removals, StoreFault>> + Send;

    // Writes the batch for the commit to keep; once this fails only `rollback` is left, as a commit could keep nothing.
    fn apply(&mut self, batch: Batch) -> impl Future<Output = Result<(), StoreFault>> + Send;

    // Applies and commits; a failed write undoes all, locks free on return, but a failed COMMIT may stand.
    fn commit(self, batch: Batch) -> impl Future<Output = Result<(), StoreFault>> + Send;

    // Undoes the transaction, every lock it took free once this returns: every stopped attempt's end.
    fn rollback(self) -> impl Future<Output = Result<(), StoreFault>> + Send;
}

pub trait AccountRepository: Send {
    // Takes the account whole to the end, waiting `LOCK_TIMEOUT` at most for writes in flight; later ones wait.
    fn lock(&mut self, account: &AccountId) -> impl Future<Output = Result<(), StoreFault>> + Send;

    // The accounts named so far, each once in id order, with the order each was named in.
    fn find(
        &mut self,
        ids: &[AccountId],
    ) -> impl Future<Output = Result<Vec<Account>, StoreFault>> + Send;
}

pub trait FenceRepository: Send {
    // The account's fence as last raised or released, with its order; none before its first.
    fn find(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Option<AccountFence>, StoreFault>> + Send;
}

pub trait ScopeRepository: Send {
    // Stored heads, locking none: those access is judged by before any lock, and a governing id's tree.
    fn find(
        &mut self,
        keys: &[ScopeKey],
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send;

    // One pass in key order, each scope in its mode, inserting an absent scope's head to create.
    fn lock(
        &mut self,
        locks: &ScopeLocks,
    ) -> impl Future<Output = Result<Vec<HeldScope>, StoreFault>> + Send;

    // Every overlay of a dying tree, whoever's, locked for its death in ascending key order.
    fn lock_governed(
        &mut self,
        trees: &[Writable],
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send;

    // Every scope the account owns, in key order, locking none.
    fn find_owned(
        &mut self,
        owner: &AccountId,
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send;

    // A scope its owner's erasure ends, then a tree's overlays, each in `Update`, in key order as a death takes them.
    fn lock_with_overlays(
        &mut self,
        scope: &ScopeKey,
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send;

    // Scopes dead before this time that keep their rows, longest dead first, after the given one, locking none.
    fn find_dead_before(
        &mut self,
        after: Option<&Dated<ScopeKey>>,
        before: EpochMs,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Dated<ScopeKey>>, StoreFault>> + Send;
}

// A read that locks no row answers the rows and the heads of the scopes it was asked in, from one statement.
pub trait RowRepository: Send {
    // Rows at these addresses, present, dead or spent, locking none: those in scopes the reader neither owns nor holds.
    fn find(
        &mut self,
        rows: &[RowAddress],
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send;

    // The rows at these addresses, present, dead or spent, locked for the admission.
    fn lock(
        &mut self,
        rows: &[RowAddress],
    ) -> impl Future<Output = Result<Vec<StoredRow>, StoreFault>> + Send;

    // Global ids' advisory locks, in one statement in ascending order of their lock keys.
    fn lock_ids(
        &mut self,
        keys: &[RecordKey],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    // Where global ids are held, in any scope, spent ids included, in one statement.
    fn find_holders(
        &mut self,
        keys: &[RecordKey],
    ) -> impl Future<Output = Result<Vec<RowAddress>, StoreFault>> + Send;

    // Each group's greatest serial among its stored alive rows; a group without one is absent.
    fn find_max_serials(
        &mut self,
        groups: &[SerialGroup],
    ) -> impl Future<Output = Result<BTreeMap<SerialGroup, Serial>, StoreFault>> + Send;

    // The child type's rows whose parent field names one of these parents.
    fn find_children(
        &mut self,
        parents: &[RowAddress],
        child_type: TypeId,
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send;

    // Every alive row of one scope, reading no dead or spent one.
    fn find_alive(
        &mut self,
        scope: &ScopeKey,
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send;

    // The scope's alive rows of the field's type whose field, a findable ref, names one of the ids.
    fn find_by_ref(
        &mut self,
        scope: &ScopeKey,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send;

    // Every row of one type in one scope, present, dead or spent.
    fn find_by_type(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send;

    // Every row of a type, present, dead or spent, in each alive overlay of the account's own trees, with their heads.
    fn find_in_overlays(
        &mut self,
        owner: &AccountId,
        type_id: TypeId,
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send;

    // The field's alive rows naming an id in its alive overlays of these trees it owns, beside those overlays' heads.
    fn find_by_ref_in_overlays(
        &mut self,
        owner: &AccountId,
        trees: &[TreeId],
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<FoundRows, StoreFault>> + Send;
}

pub trait RevisionRepository: Send {
    // The kept revisions at these keys: the `{rev}` bases a merge names.
    fn find(
        &mut self,
        keys: &[RevisionKey],
    ) -> impl Future<Output = Result<Vec<Revision>, StoreFault>> + Send;
}

pub trait ReplicaRepository: Send {
    // Binds, inserts and locks the replica at once; its own account marks it `seen` at `now`, another leaves it.
    fn bind(
        &mut self,
        replica: &ReplicaId,
        account: &AccountId,
        now: EpochMs,
    ) -> impl Future<Output = Result<Bound, StoreFault>> + Send;

    // A replica as it is bound, locked, or none: what a push reads without binding it.
    fn lock(
        &mut self,
        replica: &ReplicaId,
    ) -> impl Future<Output = Result<Option<Replica>, StoreFault>> + Send;

    // Replicas last seen before this time, longest unseen first, after the given one, locking none.
    fn find_seen_before(
        &mut self,
        after: Option<&Dated<ReplicaId>>,
        before: EpochMs,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Dated<ReplicaId>>, StoreFault>> + Send;

    // These replicas as they are bound, each locked; one that is gone is left out.
    fn lock_all(
        &mut self,
        replicas: &[ReplicaId],
    ) -> impl Future<Output = Result<Vec<Replica>, StoreFault>> + Send;

    // Every replica bound to the account, locked in id order, as a sweep locks them.
    fn lock_owned(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Vec<ReplicaId>, StoreFault>> + Send;
}

pub trait ResultRepository: Send {
    fn find(
        &mut self,
        keys: &[ResultKey],
    ) -> impl Future<Output = Result<Vec<StoredResult>, StoreFault>> + Send;
}

pub trait RequestRepository: Send {
    // The request row, under the request's own lock.
    fn lock(
        &mut self,
        key: &RequestKey,
    ) -> impl Future<Output = Result<Option<Request>, StoreFault>> + Send;

    // Requests started before this time, earliest first, after the given one, locking none.
    fn find_started_before(
        &mut self,
        after: Option<&Dated<RequestKey>>,
        before: EpochMs,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Dated<RequestKey>>, StoreFault>> + Send;

    // Each request's start, its row locked so writers wait and readers see it whole; a gone one is left out.
    fn lock_started(
        &mut self,
        keys: &[RequestKey],
    ) -> impl Future<Output = Result<BTreeMap<RequestKey, EpochMs>, StoreFault>> + Send;

    // Every request of the account, locked in key order, as a sweep locks them.
    fn lock_owned(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Vec<RequestKey>, StoreFault>> + Send;
}

// A field a read across an owner's overlays finds by: a findable ref of an overlay type, naming ids of global space.
pub struct OwnerWideRef<'r> {
    findable: FindableRef<'r>,
}

impl<'r> OwnerWideRef<'r> {
    pub fn new(registry: &'r Registry, field: &'r FieldDecl) -> Result<Self, StoreFault> {
        let findable = FindableRef::new(registry, field)
            .map_err(|error| StoreFault::Fault(FaultCause::RefField(error)))?;

        let type_decl = findable.type_decl();
        match type_decl.scope() {
            ScopeKind::Overlay => {}
            ScopeKind::Product(_) | ScopeKind::Tree => {
                return Err(StoreFault::Fault(FaultCause::OverlaylessTypeOwnerWide {
                    type_name: type_decl.name().into(),
                    field: field.name().into(),
                }));
            }
        }

        let named = findable.target();
        match named.identity().space() {
            IdSpace::Global => Ok(Self { findable }),
            IdSpace::Scope => Err(StoreFault::Fault(FaultCause::ScopedRefOwnerWide {
                type_name: type_decl.name().into(),
                field: field.name().into(),
                named: named.name().into(),
            })),
        }
    }

    pub fn type_decl(&self) -> &'r TypeDecl {
        self.findable.type_decl()
    }

    pub fn field(&self) -> &'r FieldDecl {
        self.findable.field()
    }
}

// One snapshot: the heads, the pages and totals a pull reads, and the typed reads products make.
pub trait ReadTransaction: Send {
    fn find_epoch(&mut self) -> impl Future<Output = Result<Epoch, StoreFault>> + Send;

    fn find_accounts(
        &mut self,
        ids: &[AccountId],
    ) -> impl Future<Output = Result<Vec<Account>, StoreFault>> + Send;

    // Whether the account's writes open: a hello asks it, and an upgrade once its socket is in the roster.
    fn find_account_state(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<AccountState, StoreFault>> + Send;

    fn find_scopes(
        &mut self,
        keys: &[ScopeKey],
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send;

    // What the store holds of the account: a scope it owns, alive or dead, a replica or a request.
    fn find_footprint(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Footprint, StoreFault>> + Send;

    // The greatest server stamp's ms any scope stores, which the engine's clock starts above.
    fn find_clock_floor(&mut self) -> impl Future<Output = Result<ClockFloor, StoreFault>> + Send;

    // Rows with `seq <= as_of` that are present, or dead or spent of a derived type, past the mark.
    fn read_boot_page(
        &mut self,
        scope: &ScopeKey,
        position: &BootPosition,
        budget: ByteCount,
    ) -> impl Future<Output = Result<FeedPage, StoreFault>> + Send;

    // A hello's holdsRecords: whether the scope holds a visible row of any of the types, asked once.
    fn holds_visible(
        &mut self,
        scope: &ScopeKey,
        types: &[&TypeDecl],
    ) -> impl Future<Output = Result<bool, StoreFault>> + Send;

    // A hello's holdings: the scope's visible rows of the type, tallied where they are stored.
    fn tally_visible(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
    ) -> impl Future<Output = Result<Tally, StoreFault>> + Send;

    // The rows a boot at `as_of` keeps, counted.
    fn count_boot_rows(
        &mut self,
        scope: &ScopeKey,
        as_of: Seq,
    ) -> impl Future<Output = Result<u64, StoreFault>> + Send;

    // Every row after the mark, dead ones thin.
    fn read_live_page(
        &mut self,
        scope: &ScopeKey,
        after: &FeedMark,
        budget: ByteCount,
    ) -> impl Future<Output = Result<FeedPage, StoreFault>> + Send;

    // The type's present and dead rows of the scope, decoded, in id order.
    fn find_rows(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
    ) -> impl Future<Output = Result<Vec<Row>, StoreFault>> + Send;

    fn find_rows_by_ids(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<Vec<Row>, StoreFault>> + Send;

    // The types' present and dead rows of every alive scope the account owns, his products', trees' and overlays'.
    fn find_owned_rows(
        &mut self,
        owner: &AccountId,
        types: &[&TypeDecl],
    ) -> impl Future<Output = Result<OwnedRows, StoreFault>> + Send;

    // The types' present and dead rows of each alive scope asked, each type in the scopes of its kind.
    fn find_rows_in_scopes(
        &mut self,
        scopes: &[ScopeKey],
        types: &[&TypeDecl],
    ) -> impl Future<Output = Result<OwnedRows, StoreFault>> + Send;

    // The field's alive rows naming an id in each alive overlay he keeps of a tree he owns; `OwnerWideRef` proves it.
    fn find_owned_by_ref(
        &mut self,
        owner: &AccountId,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, StoreFault>> + Send;
}

// The store's epoch: every cursor names it, and a reset follows its change. D-18 keeps it within a hello's widest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Epoch(Box<str>);

impl Epoch {
    pub const MAX_BYTES: usize = 64;

    pub fn new(text: &str) -> Result<Self, EpochError> {
        if text.is_empty() {
            return Err(EpochError::Empty);
        }
        if text.len() > Self::MAX_BYTES {
            return Err(EpochError::TooLong { bytes: text.len() });
        }

        let escaped = text.chars().find(|character| Canonical::escape(*character).is_some());
        match escaped {
            Some(character) => Err(EpochError::Escaped { character }),
            None => Ok(Self(text.into())),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    // Its bytes as lowercase hex, which a store sends inside a query whatever its quoting.
    pub fn hex(&self) -> String {
        self.0.bytes().map(|byte| format!("{byte:02x}")).collect()
    }
}

// The epoch a client says it read in: any text but an empty one, so a claim no store could hold is another epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedEpoch(Box<str>);

impl ExpectedEpoch {
    pub fn parse(claim: &Json) -> Option<Self> {
        let claim = claim.as_str().filter(|claim| !claim.is_empty())?;
        Some(Self(claim.into()))
    }

    pub fn names(&self, epoch: &Epoch) -> bool {
        *self.0 == *epoch.as_str()
    }
}

// An owner's display name, which a tree page's header shows, and the order the platform named it in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    id: AccountId,
    name: AccountName,
    name_order: NameOrder,
}

impl Account {
    pub fn new(id: AccountId, name: AccountName, name_order: NameOrder) -> Self {
        Self {
            id,
            name,
            name_order,
        }
    }

    pub fn id(&self) -> &AccountId {
        &self.id
    }

    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    pub fn name_order(&self) -> NameOrder {
        self.name_order
    }

    // A name the platform sent before the one kept, which a put that ran late must not bring back.
    pub fn is_older_than(&self, kept: &Account) -> bool {
        self.name_order < kept.name_order
    }
}

// Whether an account's writes open: none of one whose fence stands, or of one erased for good, whatever its fence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountState {
    Open,
    Fenced,
    Erased,
}

impl AccountState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Fenced => "fenced",
            Self::Erased => "erased",
        }
    }
}

// What the store holds of an account, all a link would erase with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Footprint {
    Holds,
    Empty,
}

impl Footprint {
    // A scope it owns, alive or dead, a replica or a request is data a link would erase with the account.
    pub fn new(holds_scopes: bool, holds_replicas: bool, holds_requests: bool) -> Self {
        if holds_scopes || holds_replicas || holds_requests {
            return Self::Holds;
        }

        Self::Empty
    }

    pub fn holds(self) -> bool {
        match self {
            Self::Holds => true,
            Self::Empty => false,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Holds => "holds",
            Self::Empty => "empty",
        }
    }
}

// An account's fence at the order last asked, standing until released at it or later, then kept as its high-water mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountFence {
    account: AccountId,
    order: FenceOrder,
    standing: bool,
}

impl AccountFence {
    pub fn new(account: AccountId, order: FenceOrder, standing: bool) -> Self {
        Self {
            account,
            order,
            standing,
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn order(&self) -> FenceOrder {
        self.order
    }

    pub fn is_standing(&self) -> bool {
        self.standing
    }
}

// A scope dead since `at` keeps its rows until they are purged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeState {
    Alive,
    Dead { at: EpochMs },
    Purged { at: EpochMs },
}

impl ScopeState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Alive => "alive",
            Self::Dead { .. } => "dead",
            Self::Purged { .. } => "purged",
        }
    }
}

// A scope's row, built per kind: an account's scopes are the account's, a tree its governor's.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeHead {
    key: ScopeKey,
    owner: AccountId,
    governor: Option<RowAddress>,
    state: ScopeState,
    seq: Seq,
    counters: BTreeMap<TypeId, u64>,
    digest: Digest,
    open: bool,
    clock_ms: u64,
}

impl ScopeHead {
    pub fn product(account: AccountId, product: ProductName) -> Self {
        let key = ScopeKey::named(&ScopePlace::Product {
            account: account.clone(),
            product,
        });
        Self::created(key, account, None)
    }

    // A tree, governed by the record of the governor type that bears the tree's id.
    pub fn tree(
        tree: TreeId,
        owner: AccountId,
        governing_scope: ScopeKey,
        governor: TypeId,
    ) -> Result<Self, IdError> {
        let governing = RecordKey::governing(governor, &tree)?;
        let governor = RowAddress::new(governing_scope, governing);

        let key = ScopeKey::named(&ScopePlace::Tree(tree));
        Ok(Self::created(key, owner, Some(governor)))
    }

    pub fn overlay(account: AccountId, tree: TreeId) -> Self {
        let key = ScopeKey::named(&ScopePlace::Overlay {
            account: account.clone(),
            tree,
        });
        Self::created(key, account, None)
    }

    // Alive at seq 0 with digest 0, as every scope is created.
    fn created(key: ScopeKey, owner: AccountId, governor: Option<RowAddress>) -> Self {
        Self {
            key,
            owner,
            governor,
            state: ScopeState::Alive,
            seq: Seq::ZERO,
            counters: BTreeMap::new(),
            digest: Digest::ZERO,
            open: false,
            clock_ms: 0,
        }
    }

    pub fn with_seq(self, seq: Seq) -> Self {
        Self { seq, ..self }
    }

    pub fn with_counter(mut self, type_id: TypeId, count: u64) -> Self {
        self.counters.insert(type_id, count);
        self
    }

    pub fn with_digest(self, digest: Digest) -> Self {
        Self { digest, ..self }
    }

    pub fn with_open(self, open: bool) -> Self {
        Self { open, ..self }
    }

    // A server stamp written here: the scope keeps the greatest ms, which the clock floor reads.
    pub fn with_server_stamp(self, stamp: &ServerStamp) -> Self {
        Self {
            clock_ms: self.clock_ms.max(stamp.stamp().ms()),
            ..self
        }
    }

    // The state a store keeps, beside what it keeps of the scope's rows.
    pub fn with_state(self, state: ScopeState) -> Self {
        Self { state, ..self }
    }

    pub fn killed(self, at: EpochMs) -> Self {
        self.with_state(ScopeState::Dead { at })
    }

    // A dead scope's head without rows, kept so its key is never created again; none for any other state.
    pub fn purged(self) -> Option<PurgedScope> {
        match self.state {
            ScopeState::Dead { at } => Some(PurgedScope {
                head: Self {
                    state: ScopeState::Purged { at },
                    counters: BTreeMap::new(),
                    digest: Digest::ZERO,
                    ..self
                },
                end: PurgeEnd::Stays,
            }),
            ScopeState::Alive | ScopeState::Purged { .. } => None,
        }
    }

    // A closed account's scope, head and rows going so its key frees; none for an alive tree, not yet heard dead.
    pub fn erased(self, _: &ClosedAccount) -> Option<PurgedScope> {
        if self.is_tree() && self.is_alive() {
            return None;
        }

        Some(PurgedScope {
            head: self,
            end: PurgeEnd::Goes,
        })
    }

    pub fn key(&self) -> &ScopeKey {
        &self.key
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    // The record that governs a tree; an overlay is governed by the tree its key names.
    pub fn governor(&self) -> Option<&RowAddress> {
        self.governor.as_ref()
    }

    pub fn state(&self) -> ScopeState {
        self.state
    }

    pub fn is_tree(&self) -> bool {
        match self.key.place() {
            ScopePlace::Tree(_) => true,
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => false,
        }
    }

    pub fn is_alive(&self) -> bool {
        match self.state {
            ScopeState::Alive => true,
            ScopeState::Dead { .. } | ScopeState::Purged { .. } => false,
        }
    }

    pub fn seq(&self) -> Seq {
        self.seq
    }

    // Whether a later read finds the scope where this one did: a write bumps its seq, a death changes its state.
    pub fn stands_in(&self, later: &ScopeHead) -> bool {
        self.seq == later.seq && self.state == later.state
    }

    // A capped type's alive records; a type the scope never held reads 0.
    pub fn counter(&self, type_id: TypeId) -> u64 {
        self.counters.get(&type_id).copied().unwrap_or(0)
    }

    pub fn counters(&self) -> &BTreeMap<TypeId, u64> {
        &self.counters
    }

    pub fn digest(&self) -> Digest {
        self.digest
    }

    pub fn open(&self) -> bool {
        self.open
    }

    pub fn clock_ms(&self) -> u64 {
        self.clock_ms
    }
}

// Only `ScopeHead::purged` and `ScopeHead::erased` make one, deciding whether the head stays.
#[derive(Clone, Debug, PartialEq)]
pub struct PurgedScope {
    head: ScopeHead,
    end: PurgeEnd,
}

impl PurgedScope {
    pub fn key(&self) -> &ScopeKey {
        self.head.key()
    }

    pub fn end(&self) -> PurgeEnd {
        self.end
    }
}

// What becomes of a purged scope's head: kept purged by a sweep, or gone with an erased account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PurgeEnd {
    Stays,
    Goes,
}

// How a lock pass holds a scope row, weakest first: guarded, kept, written, dying.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LockMode {
    KeyShare,
    Share,
    NoKeyUpdate,
    Update,
}

impl LockMode {
    // Whether a scope so locked stays as it is found, its rows with it: a guard holds off its death alone.
    pub fn holds_still(self) -> bool {
        match self {
            Self::KeyShare => false,
            Self::Share | Self::NoKeyUpdate | Self::Update => true,
        }
    }
}

// One scope of a lock pass: its mode, and the head to insert first when the scope is absent.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeLock {
    mode: LockMode,
    created: Option<ScopeHead>,
}

impl ScopeLock {
    pub fn mode(&self) -> LockMode {
        self.mode
    }

    pub fn created(&self) -> Option<&ScopeHead> {
        self.created.as_ref()
    }
}

// Each scope once, in key order, at its strongest mode; only what `access` judged, and what a sweep purges.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScopeLocks {
    locks: BTreeMap<ScopeKey, ScopeLock>,
}

impl ScopeLocks {
    pub fn new() -> Self {
        Self::default()
    }

    // A scope its caller may write, in whatever mode its step takes.
    pub fn lock(&mut self, scope: &Writable, mode: LockMode) {
        self.ask(scope.scope(), mode);
    }

    // As `lock`, its head inserted first when it is absent. A tree's is inserted by its governing create alone.
    pub fn create(&mut self, scope: &Writable, mode: LockMode) {
        let created = match scope.scope().place() {
            ScopePlace::Product { account, product } => Some(ScopeHead::product(account, product)),
            ScopePlace::Overlay { account, tree } => Some(ScopeHead::overlay(account, tree)),
            ScopePlace::Tree(_) => None,
        };
        self.ask(scope.scope(), mode).created = created;
    }

    // A tree its caller only has to read, held against its death alone.
    pub fn guard(&mut self, tree: &Readable) {
        self.ask(tree.tree(), LockMode::KeyShare);
    }

    // A dead scope a sweep purges. A sweep answers nobody, so there is no access to judge, and only this crate asks.
    pub(crate) fn purge(&mut self, scope: &ScopeKey) {
        self.ask(scope, LockMode::Update);
    }

    fn ask(&mut self, scope: &ScopeKey, mode: LockMode) -> &mut ScopeLock {
        let lock = self.locks.entry(scope.clone()).or_insert(ScopeLock {
            mode,
            created: None,
        });
        lock.mode = lock.mode.max(mode);
        lock
    }

    pub fn is_empty(&self) -> bool {
        self.locks.is_empty()
    }

    pub fn locks(&self) -> &BTreeMap<ScopeKey, ScopeLock> {
        &self.locks
    }
}

// Where a row lives: its scope, its type and its id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RowAddress {
    scope: ScopeKey,
    key: RecordKey,
}

impl RowAddress {
    pub fn new(scope: ScopeKey, key: RecordKey) -> Self {
        Self { scope, key }
    }

    pub fn scope(&self) -> &ScopeKey {
        &self.scope
    }

    pub fn key(&self) -> &RecordKey {
        &self.key
    }
}

// Beside its wire: a present row's hash, a dead revivable row's body, or nothing for a spent id.
#[derive(Clone, Debug, PartialEq)]
pub enum RowState {
    Present {
        hash: RowHash,
        rc: EpochMs,
        ru: EpochMs,
    },
    Dead {
        body: Option<Canonical>,
        rc: EpochMs,
        ru: EpochMs,
    },
    Spent,
}

// A row as the store keeps it: exactly the bytes a page carries, in its place in the scope's feed.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredRow {
    address: RowAddress,
    type_decl: Arc<TypeDecl>,
    seq: Seq,
    wire: Canonical,
    state: RowState,
}

impl StoredRow {
    // An alive row stores its page form and its hash, a dead one its thin form and its body if any.
    pub fn new(scope: ScopeKey, row: &Row) -> Self {
        let type_decl = Arc::clone(row.type_decl());
        let address = RowAddress::new(scope, RecordKey::new(type_decl.id(), row.id().clone()));
        let page_form = row.page_form();

        let state = match page_form.hash() {
            Some(hash) => RowState::Present {
                hash,
                rc: row.rc(),
                ru: row.ru(),
            },
            None => RowState::Dead {
                body: row.body(),
                rc: row.rc(),
                ru: row.ru(),
            },
        };

        Self {
            address,
            type_decl,
            seq: row.seq(),
            wire: page_form.canonical().clone(),
            state,
        }
    }

    // A row as a store reads it back: each part as it was stored, nothing decoded.
    pub fn loaded(
        scope: ScopeKey,
        type_decl: Arc<TypeDecl>,
        id: RecordId,
        seq: Seq,
        wire: Canonical,
        state: RowState,
    ) -> Self {
        Self {
            address: RowAddress::new(scope, RecordKey::new(type_decl.id(), id)),
            type_decl,
            seq,
            wire,
            state,
        }
    }

    // An id that died where its type keeps no dead rows: the thin form it died in.
    pub fn spent(
        scope: ScopeKey,
        type_decl: Arc<TypeDecl>,
        id: RecordId,
        seq: Seq,
        thin: Canonical,
    ) -> Self {
        Self::loaded(scope, type_decl, id, seq, thin, RowState::Spent)
    }

    pub fn address(&self) -> &RowAddress {
        &self.address
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }

    // A row built under the store's registry, by any load of it, passes; one of another is a fault naming both.
    pub fn check_registry(&self, registry: &Registry) -> Result<(), StoreFault> {
        registry
            .check_declared(&self.type_decl)
            .map_err(|foreign| StoreFault::Fault(FaultCause::ForeignRow(Box::new(foreign))))
    }

    pub fn seq(&self) -> Seq {
        self.seq
    }

    pub fn wire(&self) -> &Canonical {
        &self.wire
    }

    pub fn state(&self) -> &RowState {
        &self.state
    }

    // h(row) for the digest: an alive row's stored hash, none for a dead or spent one.
    pub fn hash(&self) -> Option<RowHash> {
        match &self.state {
            RowState::Present { hash, .. } => Some(*hash),
            RowState::Dead { .. } | RowState::Spent => None,
        }
    }

    // The full form it keeps: an alive row's wire, a dead row's body; none for a row kept thin.
    pub fn full_form(&self) -> Option<&Canonical> {
        match &self.state {
            RowState::Present { .. } => Some(&self.wire),
            RowState::Dead { body, .. } => body.as_ref(),
            RowState::Spent => None,
        }
    }

    // The form the record decodes from: a dead row's body when it keeps one, else its wire.
    pub fn record_form(&self) -> &Canonical {
        match &self.state {
            RowState::Dead {
                body: Some(body), ..
            } => body,
            RowState::Present { .. } | RowState::Dead { body: None, .. } | RowState::Spent => {
                &self.wire
            }
        }
    }

    // The row or thin record stored; one naming another record, or other counts than its columns, has no place here.
    pub fn stored(&self) -> Result<Stored, StoreFault> {
        let json = Json::parse(self.record_form().as_str().as_bytes()).map_err(|error| {
            StoreFault::Fault(FaultCause::RowNotJson {
                row: Box::new(self.address.clone()),
                type_name: self.type_decl.name().into(),
                error,
            })
        })?;

        let id = self.address.key().id();
        let named_type = json.get("t").and_then(Json::as_str);
        let named_id = json.get("id").map(Canonical::new);
        if named_type != Some(self.type_decl.name()) || named_id.as_ref() != Some(id.canonical()) {
            return Err(StoreFault::Fault(FaultCause::RowMisplaced {
                row: Box::new(self.address.clone()),
                type_name: self.type_decl.name().into(),
                named_type: named_type.map(Box::from),
                named_id,
            }));
        }

        let (rc, ru) = match &self.state {
            RowState::Present { rc, ru, .. }
            | RowState::Dead {
                body: Some(_),
                rc,
                ru,
            } => (Some(rc.get()), Some(ru.get())),
            RowState::Dead { body: None, .. } | RowState::Spent => (None, None),
        };
        for (column, stored) in [("seq", Some(self.seq.get())), ("rc", rc), ("ru", ru)] {
            let named = json.get(column).and_then(Json::as_number).and_then(Number::safe_count);
            if named != stored {
                return Err(StoreFault::Fault(FaultCause::RowMiscounted {
                    row: Box::new(self.address.clone()),
                    type_name: self.type_decl.name().into(),
                    column,
                    stored,
                    named,
                }));
            }
        }

        let record = Record::decode(&self.type_decl, &json).map_err(|error| {
            StoreFault::Fault(FaultCause::RowUndecodable {
                row: Box::new(self.address.clone()),
                type_name: self.type_decl.name().into(),
                error,
            })
        })?;

        let id = id.clone();
        match &self.state {
            RowState::Present { rc, ru, .. } | RowState::Dead { rc, ru, .. } => {
                Ok(Stored::Row(Row::new(id, record, self.seq, *rc, *ru)))
            }
            RowState::Spent => Ok(Stored::Spent(Spent::new(id, record, self.seq))),
        }
    }

    // The record in its place; a spent id is no row.
    pub fn row(&self) -> Result<Option<Row>, StoreFault> {
        match self.stored()? {
            Stored::Row(row) => Ok(Some(row)),
            Stored::Spent(_) => Ok(None),
        }
    }

    // The records these hold, each at its address; a spent id is no row.
    pub fn rows(stored: &[StoredRow]) -> Result<BTreeMap<RowAddress, Row>, StoreFault> {
        let mut rows = BTreeMap::new();
        for row in stored {
            if let Some(found) = row.row()? {
                rows.insert(row.address().clone(), found);
            }
        }
        Ok(rows)
    }
}

// Rows in address order and their asked scopes' heads of the same moment; whoever is told the rows is judged by them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundRows {
    heads: BTreeMap<ScopeKey, Option<ScopeHead>>,
    rows: Vec<StoredRow>,
}

impl FoundRows {
    pub fn new(asked: &BTreeSet<&ScopeKey>, found: Vec<ScopeHead>, rows: Vec<StoredRow>) -> Self {
        let mut heads: BTreeMap<ScopeKey, Option<ScopeHead>> =
            asked.iter().map(|scope| ((*scope).clone(), None)).collect();
        for head in found {
            heads.insert(head.key().clone(), Some(head));
        }

        let mut rows = rows;
        rows.sort_by(|row, next| row.address().cmp(next.address()));
        Self { heads, rows }
    }

    // Each scope asked, with the head that stood beside its rows; none where no scope stood.
    pub fn heads(&self) -> &BTreeMap<ScopeKey, Option<ScopeHead>> {
        &self.heads
    }

    // The rows of the scopes among them that the reader reads.
    pub fn read_by(self, reader: Reader<'_>) -> Vec<StoredRow> {
        let reads = |scope: &ScopeKey| {
            let head = self.heads.get(scope).and_then(Option::as_ref);
            head.is_some_and(|head| reader.reads(head))
        };
        self.rows.into_iter().filter(|row| reads(row.address().scope())).collect()
    }

    // The rows of the scopes among them that stand alive and are the reader's own.
    pub fn owned_by(self, reader: Reader<'_>) -> Vec<StoredRow> {
        let owns = |scope: &ScopeKey| {
            let head = self.heads.get(scope).and_then(Option::as_ref);
            head.is_some_and(|head| head.is_alive() && reader.owns(head))
        };
        self.rows.into_iter().filter(|row| owns(row.address().scope())).collect()
    }

    // Every row, to whoever reads all the scopes asked: `not-found` once one is closed, dead or gone.
    pub fn readable(self, reader: Reader<'_>) -> Result<Vec<StoredRow>, Refusal> {
        let mut heads = self.heads.values();
        if !heads.all(|head| head.as_ref().is_some_and(|head| reader.reads(head))) {
            return Err(Refusal::new(RefusalCode::NotFound));
        }
        Ok(self.rows)
    }
}

// An account's rows by scope and type, each type's in id order; a spent id is no row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnedRows {
    scopes: BTreeMap<ScopeKey, BTreeMap<TypeId, Vec<Row>>>,
}

impl OwnedRows {
    pub fn new() -> Self {
        Self::default()
    }

    // The stored row decoded into its place among its scope's of its type, by id; a spent id adds none.
    pub fn add(&mut self, stored: &StoredRow) -> Result<(), StoreFault> {
        let Some(row) = stored.row()? else {
            return Ok(());
        };

        let address = stored.address();
        let types = self.scopes.entry(address.scope().clone()).or_default();
        let rows = types.entry(address.key().type_id()).or_default();
        let place = rows.partition_point(|held| held.id() < row.id());
        rows.insert(place, row);

        Ok(())
    }

    // The scope's rows of the type; none where it holds none, or is not his or not alive.
    pub fn rows(&self, scope: &ScopeKey, type_id: TypeId) -> &[Row] {
        let types = self.scopes.get(scope);
        types.and_then(|types| types.get(&type_id)).map(Vec::as_slice).unwrap_or_default()
    }
}

// A record as a scope stores it: a row, or a spent id.
#[derive(Clone, Debug, PartialEq)]
pub enum Stored {
    Row(Row),
    Spent(Spent),
}

impl Stored {
    pub fn id(&self) -> &RecordId {
        match self {
            Self::Row(row) => row.id(),
            Self::Spent(spent) => spent.id(),
        }
    }

    pub fn record(&self) -> &Record {
        match self {
            Self::Row(row) => row.record(),
            Self::Spent(spent) => spent.record(),
        }
    }

    pub fn seq(&self) -> Seq {
        match self {
            Self::Row(row) => row.seq(),
            Self::Spent(spent) => spent.seq(),
        }
    }

    // The row while its record is alive, which is all a command resolves to.
    pub fn alive_row(&self) -> Option<&Row> {
        match self {
            Self::Row(row) => Some(row).filter(|row| row.record().is_alive()),
            Self::Spent(_) => None,
        }
    }
}

// An id spent where its type keeps no dead rows: the thin record it died in, and that death's seq.
#[derive(Clone, Debug, PartialEq)]
pub struct Spent {
    id: RecordId,
    record: Arc<Record>,
    seq: Seq,
}

impl Spent {
    pub fn new(id: RecordId, record: Record, seq: Seq) -> Self {
        Self {
            id,
            record: Arc::new(record),
            seq,
        }
    }

    // The form it is stored and paged in, which holds no time of a row's.
    pub fn thin_form(&self) -> Canonical {
        let id = self.id.clone();
        let row = Row::new(
            id,
            Record::clone(&self.record),
            self.seq,
            EpochMs::ZERO,
            EpochMs::ZERO,
        );
        row.page_form().canonical().clone()
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    pub fn record(&self) -> &Record {
        &self.record
    }

    pub fn seq(&self) -> Seq {
        self.seq
    }
}

// A text field of one row, whose superseded heads the revision table keeps.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextField {
    row: RowAddress,
    field: FieldId,
}

impl TextField {
    pub fn new(row: RowAddress, field: FieldId) -> Self {
        Self { row, field }
    }

    pub fn row(&self) -> &RowAddress {
        &self.row
    }

    pub fn field(&self) -> FieldId {
        self.field
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RevisionKey {
    field: TextField,
    rev: Seq,
}

impl RevisionKey {
    pub fn new(field: TextField, rev: Seq) -> Self {
        Self { field, rev }
    }

    pub fn field(&self) -> &TextField {
        &self.field
    }

    pub fn rev(&self) -> Seq {
        self.rev
    }
}

// A superseded text head under its rev, with its binding's archive metadata and the server time it was replaced at.
#[derive(Clone, Debug, PartialEq)]
pub struct Revision {
    key: RevisionKey,
    text: Box<str>,
    archive: Object,
    archived_at: EpochMs,
}

impl Revision {
    pub fn new(key: RevisionKey, text: &str, archive: Object, archived_at: EpochMs) -> Self {
        Self {
            key,
            text: text.into(),
            archive,
            archived_at,
        }
    }

    pub fn key(&self) -> &RevisionKey {
        &self.key
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn archive(&self) -> &Object {
        &self.archive
    }

    pub fn archived_at(&self) -> EpochMs {
        self.archived_at
    }
}

// A replica bound to its account: the last intent the store admitted from it, and the date it was seen at.
#[derive(Clone, Debug, PartialEq)]
pub struct Replica {
    id: ReplicaId,
    account: AccountId,
    last_n: IntentNumber,
    last_seen: EpochMs,
}

impl Replica {
    pub fn new(id: ReplicaId, account: AccountId, last_seen: EpochMs) -> Self {
        Self {
            id,
            account,
            last_n: IntentNumber::ZERO,
            last_seen,
        }
    }

    pub fn with_last_n(self, last_n: IntentNumber) -> Self {
        Self { last_n, ..self }
    }

    // The last date a bind at `now` overwrites, a step back, so every bind need not write the row and its date index.
    pub fn stale_through(now: EpochMs) -> Option<EpochMs> {
        now.before(LAST_SEEN_STEP)
    }

    // Dated `now` unless its date is under a step old or ahead, so its last bind is under a step after its date.
    pub fn seen(self, now: EpochMs) -> Self {
        let is_stale = Self::stale_through(now).is_some_and(|stale| self.last_seen <= stale);
        if !is_stale {
            return self;
        }

        Self {
            last_seen: now,
            ..self
        }
    }

    pub fn id(&self) -> &ReplicaId {
        &self.id
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn last_n(&self) -> IntentNumber {
        self.last_n
    }

    pub fn last_seen(&self) -> EpochMs {
        self.last_seen
    }

    // A replica sends for the one account it is bound to.
    pub fn check_account(&self, account: &AccountId) -> Result<(), AdmitError> {
        if self.account != *account {
            return Err(AdmitError::ReplicaForeign {
                replica: self.id,
                bound_to: self.account.clone(),
            });
        }
        Ok(())
    }

    // A replica's intents run on from one to the next: one past the next leaves a gap behind it.
    pub fn check_turn(&self, n: IntentNumber) -> Result<(), AdmitError> {
        if n.get() > self.last_n.get() + 1 {
            return Err(AdmitError::Gap {
                replica: self.id,
                n,
                last_n: self.last_n,
            });
        }
        Ok(())
    }
}

// A scope as a lock pass found it: in which mode it is locked, and whether this pass inserted it.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldScope {
    head: ScopeHead,
    mode: LockMode,
    inserted: bool,
}

impl HeldScope {
    pub fn new(head: ScopeHead, mode: LockMode, inserted: bool) -> Self {
        Self {
            head,
            mode,
            inserted,
        }
    }

    pub fn head(&self) -> &ScopeHead {
        &self.head
    }

    pub fn mode(&self) -> LockMode {
        self.mode
    }

    pub fn inserted(&self) -> bool {
        self.inserted
    }

    pub fn into_head(self) -> ScopeHead {
        self.head
    }
}

// The rows a serial counts past: one type's alive rows in a scope sharing the serialNext values.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SerialGroup {
    scope: ScopeKey,
    type_id: TypeId,
    field: FieldId,
    next: Canonical,
}

impl SerialGroup {
    // The group a record numbers in: its scope, its type, the serial, and `Record::serial_next`.
    pub fn new(scope: ScopeKey, record: &Record, serial: &FieldDecl) -> Self {
        Self {
            scope,
            type_id: record.type_decl().id(),
            field: serial.id(),
            next: record.serial_next(serial),
        }
    }

    pub fn scope(&self) -> &ScopeKey {
        &self.scope
    }

    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    pub fn field(&self) -> FieldId {
        self.field
    }

    pub fn next(&self) -> &Canonical {
        &self.next
    }
}

// A replica as a push's bind found it: inserted by this bind, or already bound.
#[derive(Clone, Debug, PartialEq)]
pub struct Bound {
    replica: Replica,
    inserted: bool,
}

impl Bound {
    pub fn new(replica: Replica, inserted: bool) -> Self {
        Self { replica, inserted }
    }

    pub fn replica(&self) -> &Replica {
        &self.replica
    }

    pub fn inserted(&self) -> bool {
        self.inserted
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResultKey {
    replica: ReplicaId,
    n: IntentNumber,
}

impl ResultKey {
    pub fn new(replica: ReplicaId, n: IntentNumber) -> Self {
        Self { replica, n }
    }

    pub fn replica(&self) -> &ReplicaId {
        &self.replica
    }

    pub fn n(&self) -> IntentNumber {
        self.n
    }
}

// A replica intent's answer against its digest: none while it faults, the faults counted.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredResult {
    key: ResultKey,
    digest: PayloadDigest,
    result: Option<Json>,
    faults: u64,
}

impl StoredResult {
    pub fn new(key: ResultKey, digest: PayloadDigest, result: Option<Json>, faults: u64) -> Self {
        Self {
            key,
            digest,
            result,
            faults,
        }
    }

    pub fn key(&self) -> &ResultKey {
        &self.key
    }

    pub fn digest(&self) -> PayloadDigest {
        self.digest
    }

    pub fn result(&self) -> Option<&Json> {
        self.result.as_ref()
    }

    pub fn faults(&self) -> u64 {
        self.faults
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestKey {
    account: AccountId,
    id: RequestId,
}

impl RequestKey {
    pub fn new(account: AccountId, id: RequestId) -> Self {
        Self { account, id }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn id(&self) -> &RequestId {
        &self.id
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RequestState {
    Running,
    Done(Json),
}

// The result of a call's k-th admit, stored as its part `requestId#k`.
#[derive(Clone, Debug, PartialEq)]
pub struct RequestPart {
    k: u64,
    result: Json,
}

impl RequestPart {
    pub fn new(k: u64, result: Json) -> Self {
        Self { k, result }
    }

    pub fn k(&self) -> u64 {
        self.k
    }

    pub fn result(&self) -> &Json {
        &self.result
    }
}

// A server call deduplicated by its account and requestId: its digest, its lease and its parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    key: RequestKey,
    digest: PayloadDigest,
    state: RequestState,
    started_at: EpochMs,
    parts: Vec<RequestPart>,
}

impl Request {
    pub fn new(key: RequestKey, digest: PayloadDigest, started_at: EpochMs) -> Self {
        Self {
            key,
            digest,
            state: RequestState::Running,
            started_at,
            parts: Vec::new(),
        }
    }

    pub fn with_part(mut self, part: RequestPart) -> Self {
        self.parts.push(part);
        self
    }

    // The lease held from `now`, never from before a later holder took it.
    pub fn renewed(self, now: EpochMs) -> Self {
        Self {
            started_at: self.started_at.max(now),
            ..self
        }
    }

    pub fn done(self, result: Json) -> Self {
        Self {
            state: RequestState::Done(result),
            ..self
        }
    }

    pub fn key(&self) -> &RequestKey {
        &self.key
    }

    pub fn digest(&self) -> PayloadDigest {
        self.digest
    }

    pub fn state(&self) -> &RequestState {
        &self.state
    }

    pub fn started_at(&self) -> EpochMs {
        self.started_at
    }

    pub fn parts(&self) -> &[RequestPart] {
        &self.parts
    }

    pub fn part(&self, k: u64) -> Option<&RequestPart> {
        self.parts.iter().find(|part| part.k() == k)
    }

    // Whether a call started within `REQUEST_LEASE_MS` may still be running it.
    pub fn is_leased(&self, now: EpochMs) -> bool {
        now < self.started_at.after(REQUEST_LEASE)
    }
}

// A point in a scope's feed (seq, type, id bytes): a row's place, or the end of a seq.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedMark {
    seq: Seq,
    key: Option<RecordKey>,
}

impl FeedMark {
    pub fn new(seq: Seq, key: Option<RecordKey>) -> Self {
        Self { seq, key }
    }

    pub fn seq(&self) -> Seq {
        self.seq
    }

    pub fn key(&self) -> Option<&RecordKey> {
        self.key.as_ref()
    }
}

// Where a boot read stands: the seq it reads as of, and the mark it resumes after, never past it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootPosition {
    as_of: Seq,
    after: Option<FeedMark>,
}

impl BootPosition {
    pub fn new(as_of: Seq, after: Option<FeedMark>) -> Result<Self, PositionError> {
        if let Some(mark) = &after
            && mark.seq() > as_of
        {
            return Err(PositionError::new(as_of, mark.seq()));
        }

        Ok(Self { as_of, after })
    }

    pub fn as_of(&self) -> Seq {
        self.as_of
    }

    pub fn after(&self) -> Option<&FeedMark> {
        self.after.as_ref()
    }
}

// Which rows a feed read keeps: a live page every row, a boot present rows and derived dead ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    Live,
    Boot,
}

impl Feed {
    // Whether the read keeps the row: a boot keeps a dead or spent one only of a derived type.
    pub fn keeps(self, row: &StoredRow) -> bool {
        let derived = match row.type_decl().identity().kind() {
            IdentityKind::Derived => true,
            IdentityKind::Minted | IdentityKind::Keyed | IdentityKind::Singleton => false,
        };

        match (self, row.state()) {
            (Self::Live, RowState::Present { .. } | RowState::Dead { .. } | RowState::Spent) => {
                true
            }
            (Self::Boot, RowState::Present { .. }) => true,
            (Self::Boot, RowState::Dead { .. } | RowState::Spent) => derived,
        }
    }
}

// A page being filled: stored wire bytes in feed order, taking rows while they fit the budget.
pub struct FeedPageBuilder {
    budget: ByteCount,
    wire: String,
    bytes: usize,
    last_seq: Option<Seq>,
    next: Option<Seq>,
}

impl FeedPageBuilder {
    pub fn new(budget: ByteCount) -> Self {
        Self {
            budget,
            wire: String::new(),
            bytes: 0,
            last_seq: None,
            next: None,
        }
    }

    // Takes a row's wire at its seq, always the first, or past the budget marks the resume: false.
    pub fn offer(&mut self, seq: Seq, wire: &str) -> bool {
        if self.last_seq.is_some() && self.bytes + wire.len() > self.budget.get() {
            self.next = Some(seq);
            return false;
        }

        if self.last_seq.is_some() {
            self.wire.push(',');
        }
        self.wire.push_str(wire);
        self.bytes += wire.len();
        self.last_seq = Some(seq);
        true
    }

    // The page, with the key of the last row it took, which a store reads once, after the scan.
    pub fn finish(self, last_key: Option<RecordKey>) -> FeedPage {
        let last = self.last_seq.map(|seq| FeedMark::new(seq, last_key));

        FeedPage {
            wire: self.wire,
            last,
            next: self.next,
        }
    }
}

// Stored wire bytes in feed order, where the page's last row stands, and where the next resumes.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedPage {
    wire: String,
    last: Option<FeedMark>,
    next: Option<Seq>,
}

impl FeedPage {
    pub fn wire(&self) -> &str {
        &self.wire
    }

    // The last row's place, none on an empty page.
    pub fn last(&self) -> Option<&FeedMark> {
        self.last.as_ref()
    }

    // The seq of the first row past the page, none when the scan ended within it.
    pub fn next(&self) -> Option<Seq> {
        self.next
    }
}

// A hello's holdings: how many visible rows of one type a scope holds, and the greatest ru among them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    count: u64,
    last_written_at: Option<EpochMs>,
}

impl Tally {
    pub fn new(count: u64, last_written_at: Option<EpochMs>) -> Self {
        Self {
            count,
            last_written_at,
        }
    }

    pub fn count(self) -> u64 {
        self.count
    }

    // The greatest ru among the rows, none when there are none.
    pub fn last_written_at(self) -> Option<EpochMs> {
        self.last_written_at
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TableWrite<T> {
    Put(T),
    Delete,
}

impl<T> TableWrite<T> {
    pub fn is_delete(&self) -> bool {
        match self {
            Self::Put(_) => false,
            Self::Delete => true,
        }
    }
}

// A replica's results written at once: it prunes through its mark first, then puts its results.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResultWrite {
    pruned_through: Option<IntentNumber>,
    results: BTreeMap<IntentNumber, StoredResult>,
}

impl ResultWrite {
    pub fn put(&mut self, result: StoredResult) {
        self.results.insert(result.key().n(), result);
    }

    pub fn prune(&mut self, through: IntentNumber) {
        self.pruned_through = self.pruned_through.max(Some(through));
    }

    pub fn pruned_through(&self) -> Option<IntentNumber> {
        self.pruned_through
    }

    pub fn results(&self) -> &BTreeMap<IntentNumber, StoredResult> {
        &self.results
    }
}

// A stored row and what its record gives the indexes: peer serials, visibility, parent and the ids its refs name.
#[derive(Clone, Debug, PartialEq)]
pub struct RowWrite {
    stored_row: StoredRow,
    peer_serials: Vec<PeerSerial>,
    visible: bool,
    parent: Option<RecordId>,
    refs: BTreeMap<FieldId, RecordId>,
}

impl RowWrite {
    // The row its writer holds, stored; its parent read from what it stores, as a dump reads it.
    pub fn new(scope: ScopeKey, row: &Row) -> Self {
        let stored_row = StoredRow::new(scope, row);
        let parent = match stored_row.state() {
            RowState::Present { .. } | RowState::Dead { body: Some(_), .. } => {
                row.record().parent()
            }
            RowState::Dead { body: None, .. } | RowState::Spent => None,
        };

        Self {
            peer_serials: row.record().peer_serials(),
            visible: row.record().is_visible(),
            parent,
            refs: row.record().refs(),
            stored_row,
        }
    }

    // A joined row as step 13 writes it: whole, or thin where it died and its type keeps no dead rows.
    pub fn joined(scope: ScopeKey, row: &Row) -> Self {
        let type_decl = row.type_decl();
        let spent = !row.record().is_alive()
            && !type_decl.revivable()
            && type_decl.dead_rows() == Some(DeadRows::Spent);
        if !spent {
            return Self::new(scope, row);
        }

        let thin = row.page_form().canonical().clone();
        Self::spent(
            scope,
            Arc::clone(type_decl),
            row.id().clone(),
            row.seq(),
            thin,
        )
    }

    // An id that died where its type keeps no dead rows: the thin form it died in, holding none.
    pub fn spent(
        scope: ScopeKey,
        type_decl: Arc<TypeDecl>,
        id: RecordId,
        seq: Seq,
        thin: Canonical,
    ) -> Self {
        Self {
            stored_row: StoredRow::spent(scope, type_decl, id, seq, thin),
            peer_serials: Vec::new(),
            visible: false,
            parent: None,
            refs: BTreeMap::new(),
        }
    }

    // A row or a spent id already read, written as it stands.
    pub fn from_stored(scope: ScopeKey, read: &Stored) -> Self {
        match read {
            Stored::Row(row) => Self::new(scope, row),
            Stored::Spent(spent) => {
                let type_decl = Arc::clone(spent.record().type_decl());
                let id = spent.id().clone();
                Self::spent(scope, type_decl, id, spent.seq(), spent.thin_form())
            }
        }
    }

    // A row read back, written again whole: its record decoded once for serials, visibility, parent and refs.
    pub fn decoded(stored_row: StoredRow) -> Result<Self, StoreFault> {
        let Some(row) = stored_row.row()? else {
            return Ok(Self {
                stored_row,
                peer_serials: Vec::new(),
                visible: false,
                parent: None,
                refs: BTreeMap::new(),
            });
        };

        Ok(Self {
            peer_serials: row.record().peer_serials(),
            visible: row.record().is_visible(),
            parent: row.record().parent(),
            refs: row.record().refs(),
            stored_row,
        })
    }

    pub fn stored_row(&self) -> &StoredRow {
        &self.stored_row
    }

    pub fn peer_serials(&self) -> &[PeerSerial] {
        &self.peer_serials
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    pub fn parent(&self) -> Option<&RecordId> {
        self.parent.as_ref()
    }

    // The id each findable ref of an alive row names, by field; a dead or spent row names none.
    pub fn refs(&self) -> &BTreeMap<FieldId, RecordId> {
        &self.refs
    }
}

// A transaction's engine writes, one per key of each table, so a commit issues one per table.
#[derive(Debug, Default, PartialEq)]
pub struct Batch {
    accounts: BTreeMap<AccountId, TableWrite<Account>>,
    erasures: BTreeSet<AccountId>,
    fences: BTreeMap<AccountId, TableWrite<AccountFence>>,
    scopes: BTreeMap<ScopeKey, ScopeHead>,
    purges: BTreeMap<ScopeKey, PurgeEnd>,
    rows: BTreeMap<RowAddress, RowWrite>,
    revisions: BTreeMap<RevisionKey, TableWrite<Revision>>,
    forgotten_texts: BTreeSet<TextField>,
    revision_prune: Option<RevisionPrune>,
    replicas: BTreeMap<ReplicaId, TableWrite<Replica>>,
    results: BTreeMap<ReplicaId, ResultWrite>,
    requests: BTreeMap<RequestKey, TableWrite<Request>>,
}

impl Batch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put_account(&mut self, account: Account) {
        self.accounts.insert(account.id().clone(), TableWrite::Put(account));
    }

    // The account's row and fence go, and its erasure is kept as its mark, so no write of it opens again.
    pub fn erase_account(&mut self, account: AccountId) {
        self.accounts.insert(account.clone(), TableWrite::Delete);
        self.fences.insert(account.clone(), TableWrite::Delete);
        self.erasures.insert(account);
    }

    pub fn put_fence(&mut self, fence: AccountFence) {
        self.fences.insert(fence.account().clone(), TableWrite::Put(fence));
    }

    pub fn put_scope(&mut self, head: ScopeHead) {
        self.scopes.insert(head.key().clone(), head);
    }

    // Every row, spent id, serial and revision goes, the head updated or gone; held in `Update`, ids free on commit.
    pub fn purge(&mut self, PurgedScope { head, end }: PurgedScope) {
        self.purges.insert(head.key().clone(), end);
        match end {
            PurgeEnd::Stays => self.put_scope(head),
            PurgeEnd::Goes => {
                self.scopes.remove(head.key());
            }
        }
    }

    pub fn put_row(&mut self, row: RowWrite) {
        self.rows.insert(row.stored_row().address().clone(), row);
    }

    pub fn keep_revision(&mut self, revision: Revision) {
        self.revisions.insert(revision.key().clone(), TableWrite::Put(revision));
    }

    pub fn drop_revision(&mut self, key: RevisionKey) {
        self.revisions.insert(key, TableWrite::Delete);
    }

    // The text's whole history goes, whatever this batch keeps of it, before a prune weighs the rest.
    pub fn forget_text(&mut self, field: TextField) {
        self.forgotten_texts.insert(field);
    }

    // G6: the cut its histories take once this batch's revisions are in, the one a binding's policy states.
    pub fn prune_revisions(&mut self, prune: RevisionPrune) {
        self.revision_prune = Some(prune);
    }

    pub fn put_replica(&mut self, replica: Replica) {
        self.replicas.insert(*replica.id(), TableWrite::Put(replica));
    }

    // A replica goes with every result it has, so none finds the one without the other.
    pub fn drop_replica(&mut self, replica: ReplicaId) {
        self.replicas.insert(replica, TableWrite::Delete);
        self.prune_results(replica, IntentNumber::LAST);
    }

    pub fn put_result(&mut self, result: StoredResult) {
        self.results.entry(*result.key().replica()).or_default().put(result);
    }

    pub fn prune_results(&mut self, replica: ReplicaId, through: IntentNumber) {
        self.results.entry(replica).or_default().prune(through);
    }

    pub fn put_request(&mut self, request: Request) {
        self.requests.insert(request.key().clone(), TableWrite::Put(request));
    }

    pub fn drop_request(&mut self, key: RequestKey) {
        self.requests.insert(key, TableWrite::Delete);
    }

    pub fn is_empty(&self) -> bool {
        let engine_rows = self.accounts.is_empty()
            && self.erasures.is_empty()
            && self.fences.is_empty()
            && self.scopes.is_empty()
            && self.purges.is_empty()
            && self.rows.is_empty();
        let kept = !self.writes_revisions() && self.replicas.is_empty();
        let answered = self.results.is_empty() && self.requests.is_empty();
        engine_rows && kept && answered
    }

    pub fn accounts(&self) -> &BTreeMap<AccountId, TableWrite<Account>> {
        &self.accounts
    }

    pub fn erasures(&self) -> &BTreeSet<AccountId> {
        &self.erasures
    }

    pub fn fences(&self) -> &BTreeMap<AccountId, TableWrite<AccountFence>> {
        &self.fences
    }

    pub fn scopes(&self) -> &BTreeMap<ScopeKey, ScopeHead> {
        &self.scopes
    }

    pub fn purges(&self) -> &BTreeMap<ScopeKey, PurgeEnd> {
        &self.purges
    }

    // The scopes whose heads go with their rows.
    pub fn erased_scopes(&self) -> BTreeSet<&ScopeKey> {
        let gone = self.purges.iter().filter(|(_, end)| **end == PurgeEnd::Goes);
        gone.map(|(scope, _)| scope).collect()
    }

    pub fn rows(&self) -> &BTreeMap<RowAddress, RowWrite> {
        &self.rows
    }

    // Every row is of the store's registry, built by any load of it; the first of another is a fault naming both.
    pub fn check_registry(&self, registry: &Registry) -> Result<(), StoreFault> {
        self.rows.values().try_for_each(|write| write.stored_row().check_registry(registry))
    }

    pub fn revisions(&self) -> &BTreeMap<RevisionKey, TableWrite<Revision>> {
        &self.revisions
    }

    pub fn forgotten_texts(&self) -> &BTreeSet<TextField> {
        &self.forgotten_texts
    }

    pub fn revision_prune(&self) -> Option<&RevisionPrune> {
        self.revision_prune.as_ref()
    }

    // Whether it touches the revision table: a revision kept or dropped, a text forgotten or a history cut.
    pub fn writes_revisions(&self) -> bool {
        !self.revisions.is_empty()
            || !self.forgotten_texts.is_empty()
            || self.revision_prune.is_some()
    }

    pub fn replicas(&self) -> &BTreeMap<ReplicaId, TableWrite<Replica>> {
        &self.replicas
    }

    pub fn results(&self) -> &BTreeMap<ReplicaId, ResultWrite> {
        &self.results
    }

    pub fn requests(&self) -> &BTreeMap<RequestKey, TableWrite<Request>> {
        &self.requests
    }
}

// A key with when its retention began, ordered by time then key: the sweep's order, and where its next batch resumes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Dated<K> {
    since: EpochMs,
    key: K,
}

impl<K> Dated<K> {
    pub fn new(since: EpochMs, key: K) -> Self {
        Self { since, key }
    }

    pub fn since(&self) -> EpochMs {
        self.since
    }

    pub fn key(&self) -> &K {
        &self.key
    }
}

// How many entries a batch removes: its dropped and purged keys and what the store counts with them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Removals {
    replicas: u64,
    results: u64,
    requests: u64,
    scopes: u64,
    rows: u64,
    revisions: u64,
}

impl Removals {
    pub fn new(batch: &Batch) -> Self {
        let replicas = batch.replicas().values().map(|write| u64::from(write.is_delete()));
        let requests = batch.requests().values().map(|write| u64::from(write.is_delete()));

        Self {
            replicas: replicas.sum(),
            requests: requests.sum(),
            scopes: batch.purges().iter().map(|_| 1).sum(),
            ..Self::default()
        }
    }

    pub fn with_results(self, results: u64) -> Self {
        Self { results, ..self }
    }

    pub fn with_rows(self, rows: u64) -> Self {
        Self { rows, ..self }
    }

    pub fn with_revisions(self, revisions: u64) -> Self {
        Self { revisions, ..self }
    }

    // What two batches removed, together.
    pub fn merged(self, other: Self) -> Self {
        Self {
            replicas: self.replicas + other.replicas,
            results: self.results + other.results,
            requests: self.requests + other.requests,
            scopes: self.scopes + other.scopes,
            rows: self.rows + other.rows,
            revisions: self.revisions + other.revisions,
        }
    }

    pub fn replicas(self) -> u64 {
        self.replicas
    }

    pub fn results(self) -> u64 {
        self.results
    }

    pub fn requests(self) -> u64 {
        self.requests
    }

    pub fn scopes(self) -> u64 {
        self.scopes
    }

    pub fn rows(self) -> u64 {
        self.rows
    }

    pub fn revisions(self) -> u64 {
        self.revisions
    }
}

// What there is of each, as "1 scopes 4 rows", or "nothing".
impl fmt::Display for Removals {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let counts = [
            (self.replicas, "replicas"),
            (self.results, "results"),
            (self.requests, "requests"),
            (self.scopes, "scopes"),
            (self.rows, "rows"),
            (self.revisions, "revisions"),
        ];
        let removed = counts.into_iter().filter(|(count, _)| *count > 0);
        let removed: Vec<String> = removed.map(|(count, name)| format!("{count} {name}")).collect();
        if removed.is_empty() {
            return formatter.write_str("nothing");
        }

        formatter.write_str(&removed.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_pass_holds_each_scope_once_in_the_strongest_mode_asked_with_the_head_to_create() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let governor = registry.governor().unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let tree_id = TreeId::new("b_00000001").unwrap();
        let overlay = ScopeHead::overlay(john.clone(), tree_id.clone());
        let tree = ScopeHead::tree(tree_id, john.clone(), product.key().clone(), governor).unwrap();

        let reader = Reader::new(Some(&john));
        let read_tree = reader.readable(&tree).unwrap();
        let [product, tree, overlay] = [product.key(), tree.key(), overlay.key()]
            .map(|scope| reader.writable(scope, Some(&tree)).unwrap());

        let mut locks = ScopeLocks::new();
        locks.create(&tree, LockMode::Update);
        locks.guard(&read_tree);
        locks.create(&overlay, LockMode::KeyShare);
        locks.lock(&overlay, LockMode::NoKeyUpdate);
        locks.lock(&product, LockMode::Share);

        let held: Vec<String> = locks
            .locks()
            .iter()
            .map(|(key, lock)| {
                let creates = lock.created().map(|head| head.key().as_str());
                format!("{key} {:?} creates {creates:?}", lock.mode())
            })
            .collect();
        assert_eq!(
            held,
            [
                r#"acct:John Doe/overlay/b_00000001 NoKeyUpdate creates Some("acct:John Doe/overlay/b_00000001")"#,
                "acct:John Doe/probe Share creates None",
                "tree:b_00000001 Update creates None",
            ]
        );
    }

    #[test]
    fn found_rows_are_told_by_the_heads_beside_them_and_none_of_an_absent_scope() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let governor = registry.governor().unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let product = ScopeHead::product(jane.clone(), ProductName::new("probe").unwrap());
        let tree = |id: &str| {
            let id = TreeId::new(id).unwrap();
            ScopeHead::tree(id, jane.clone(), product.key().clone(), governor).unwrap()
        };
        let open = tree("b_00000001").with_open(true);
        let private = tree("b_00000002");
        let dead = tree("b_00000003").with_open(true).killed(EpochMs::new(5_000).unwrap());
        let absent = tree("b_00000004");

        let oak = r#"{"t": "tag", "id": "oak", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
            "f": {"label": ["Oak", "1000:0:r_bbbbbbbbbbbb"]}, "seq": 2, "rc": 1000, "ru": 1000}"#;
        let oak = Row::decode(&registry, &Json::parse(oak.as_bytes()).unwrap()).unwrap();
        let found = |scopes: &[&ScopeHead]| {
            let asked = scopes.iter().map(|scope| scope.key()).collect();
            let heads = scopes.iter().filter(|scope| scope.key() != absent.key());
            let heads: Vec<ScopeHead> = heads.map(|scope| (*scope).clone()).collect();
            let rows = heads.iter().map(|head| StoredRow::new(head.key().clone(), &oak)).collect();
            FoundRows::new(&asked, heads, rows)
        };

        let reader = Reader::new(Some(&john));
        let not_found = || Err(Refusal::new(RefusalCode::NotFound));
        let in_the_open_tree = vec![StoredRow::new(open.key().clone(), &oak)];
        assert_eq!(
            found(&[&open]).readable(reader),
            Ok(in_the_open_tree.clone())
        );
        assert_eq!(found(&[&open, &private]).readable(reader), not_found());
        assert_eq!(found(&[&open, &dead]).readable(reader), not_found());
        assert_eq!(found(&[&open, &absent]).readable(reader), not_found());
        assert_eq!(
            found(&[&absent, &dead, &private, &open]).read_by(reader),
            in_the_open_tree
        );
    }
}
