use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{AccountId, CommandId, RecordId, RecordKey, ScopeKey, ScopeRef};
use sync_core::limits::ByteCount;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::store::{MemoryStore, finished};
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::gates::Gates;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::errors::{
    AdapterReport, CallError, FaultCause, OpenError, StoreFault, TransientCause,
};
use sync_server::ports::before_pull::BeforePull;
use sync_server::ports::clock::{Clock, ClockFloor};
use sync_server::ports::product::{Elsewhere, HiddenOwners, Locked, NothingElsewhere};
use sync_server::ports::publisher::Publisher;
use sync_server::ports::store::{
    Account, AccountState, BootPosition, Epoch, FeedMark, FeedPage, OwnedRows, ReadTransaction,
    RowAddress, ScopeHead, Store, Tally,
};
use sync_server::refusal::{Refusal, RefusalCode};
use sync_server::runtimes::InlineRuntime;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber, dispatcher, subscriber};

use crate::recorded_store;

// In order: each transaction opened, snapshot read and closed, command run and line logged.
#[derive(Default)]
pub struct Log {
    events: Mutex<Vec<String>>,
}

impl Log {
    // Every action runs here: `tracing` turns a callsite off for good once a thread with no subscriber reaches it.
    pub fn record_run<F: Future>(self: &Arc<Self>, action: F) -> F::Output {
        let lines = RecordedLines::new(Arc::clone(self));
        subscriber::with_default(lines, || finished(action))
    }

    pub fn events(&self) -> Vec<String> {
        self.events.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn record_opening(&self, transaction: &str) {
        let recording = dispatcher::get_default(|lines| lines.is::<RecordedLines>());
        assert!(recording, "an action runs outside `Log::record_run`");
        self.record(transaction);
    }

    fn record(&self, event: &str) {
        self.events.lock().unwrap_or_else(PoisonError::into_inner).push(event.to_string());
    }
}

// The write transaction a recorded store fails to open, counted from its first.
pub enum FailedWrite {
    Lost(usize),
    Faulted(usize),
    Panicked(usize),
}

pub struct RecordedStore<S> {
    store: S,
    log: Arc<Log>,
    failed_write: Option<FailedWrite>,
    lost_read: Option<usize>,
}

impl<S> RecordedStore<S> {
    pub fn new(store: S, log: Arc<Log>) -> Self {
        Self {
            store,
            log,
            failed_write: None,
            lost_read: None,
        }
    }

    pub fn with_failed_write(self, failed_write: FailedWrite) -> Self {
        Self {
            failed_write: Some(failed_write),
            ..self
        }
    }

    // Loses the connection as this snapshot opens, counted from its first.
    pub fn with_lost_read(self, lost_read: usize) -> Self {
        Self {
            lost_read: Some(lost_read),
            ..self
        }
    }

    // A write transaction opening, the account's or no account's, counted from its first: it fails as told.
    pub fn open_write(&self) -> Result<(), StoreFault> {
        self.log.record_opening("write");
        let writes = self.log.events().iter().filter(|event| *event == "write").count();
        match self.failed_write {
            Some(FailedWrite::Lost(k)) if k == writes => {
                let report = AdapterReport::new("recorded", "the connection is gone");
                Err(StoreFault::Transient(TransientCause::Connection(report)))
            }
            Some(FailedWrite::Faulted(k)) if k == writes => {
                let report = AdapterReport::new("recorded", "the disk is full");
                Err(StoreFault::Fault(FaultCause::Adapter(report)))
            }
            Some(FailedWrite::Panicked(k)) if k == writes => {
                panic!("write {k} is past the end of the pool")
            }
            Some(FailedWrite::Lost(_) | FailedWrite::Faulted(_) | FailedWrite::Panicked(_))
            | None => Ok(()),
        }
    }
}

impl<S: Store> Store for RecordedStore<S> {
    type ProductStorage = S::ProductStorage;
    type Write = S::Write;
    type Read = RecordedRead<S::Read>;

    fn registry(&self) -> &Arc<Registry> {
        self.store.registry()
    }

    async fn write(&self, account: &AccountId, epoch: &Epoch) -> Result<Self::Write, OpenError> {
        self.open_write()?;
        self.store.write(account, epoch).await
    }

    async fn maintain(&self) -> Result<Self::Write, StoreFault> {
        self.open_write()?;
        self.store.maintain().await
    }

    async fn read(&self) -> Result<Self::Read, StoreFault> {
        self.log.record_opening("open");
        let reads = self.log.events().iter().filter(|event| *event == "open").count();
        if self.lost_read == Some(reads) {
            let report = AdapterReport::new("recorded", "the connection is gone");
            return Err(StoreFault::Transient(TransientCause::Connection(report)));
        }

        let read = self.store.read().await?;
        Ok(RecordedRead::new(read, Arc::clone(&self.log)))
    }
}

// The probe's engine over a recorded memory store that knows John Doe, and the wall clock it reads.
pub struct RecordedProbe {
    engine: Engine<
        RecordedStore<MemoryStore<MemoryProbeTables>>,
        ProbeRules,
        ProbeCommands,
        ProbeInverses,
        NothingElsewhere,
        ProbeProjection,
        InlineRuntime,
    >,
    wall: Arc<MemoryClock>,
    log: Arc<Log>,
}

impl RecordedProbe {
    pub fn new(failed_write: Option<FailedWrite>) -> Self {
        Self::publishing_to(Arc::new(MemoryPublisher::new()), failed_write)
    }

    pub fn publishing_to(publisher: Arc<dyn Publisher>, failed_write: Option<FailedWrite>) -> Self {
        let binding = ProbeBinding::new().unwrap().into_binding();
        let log = Arc::new(Log::default());
        let state = r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#;
        let store = recorded_store(state, binding.registry(), &log).unwrap();
        let store = match failed_write {
            Some(failed_write) => store.with_failed_write(failed_write),
            None => store,
        };
        let wall = Arc::new(MemoryClock::new(EpochMs::new(1_000_000).unwrap()));

        let engine = Engine::new(
            ServedStore::new(store, Epoch::new("Epoch one").unwrap()),
            binding,
            EngineClock::new(
                ServerClock::new(0, 0).unwrap(),
                Arc::clone(&wall) as Arc<dyn Clock>,
            ),
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            publisher,
            InlineRuntime::new(),
        );
        Self {
            engine: engine.unwrap(),
            wall,
            log,
        }
    }

    pub fn engine(
        &self,
    ) -> &Engine<
        RecordedStore<MemoryStore<MemoryProbeTables>>,
        ProbeRules,
        ProbeCommands,
        ProbeInverses,
        NothingElsewhere,
        ProbeProjection,
        InlineRuntime,
    > {
        &self.engine
    }

    pub fn wall(&self) -> &MemoryClock {
        &self.wall
    }

    pub fn log(&self) -> &Arc<Log> {
        &self.log
    }
}

// A product that hides one owner from one account, and logs whom it is asked about.
pub struct HidingOne {
    account: AccountId,
    owner: AccountId,
    log: Arc<Log>,
}

impl HidingOne {
    pub fn new(account: AccountId, owner: AccountId, log: Arc<Log>) -> Self {
        Self {
            account,
            owner,
            log,
        }
    }
}

impl<T: Send> Elsewhere<T> for HidingOne {
    async fn held<L: Locked<T>>(
        &self,
        _keys: &[RecordKey],
        _locked: &mut L,
    ) -> Result<Vec<RecordKey>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_hidden_owners(
        &self,
        account: &AccountId,
        owners: &BTreeSet<AccountId>,
        _storage: &mut T,
    ) -> Result<HiddenOwners, StoreFault> {
        let asked: Vec<&str> = owners.iter().map(AccountId::as_str).collect();
        self.log.record(&format!(
            "{} asks of {}",
            account.as_str(),
            asked.join(", ")
        ));

        let hidden =
            owners.iter().filter(|owner| *account == self.account && **owner == self.owner);
        Ok(HiddenOwners::new(hidden.cloned().collect()))
    }
}

// A snapshot that logs each read, and its closing when the action lets it go.
pub struct RecordedRead<R> {
    read: R,
    log: Arc<Log>,
}

impl<R> RecordedRead<R> {
    pub fn new(read: R, log: Arc<Log>) -> Self {
        Self { read, log }
    }
}

impl<R> Drop for RecordedRead<R> {
    fn drop(&mut self) {
        self.log.record("close");
    }
}

impl<R: ReadTransaction> ReadTransaction for RecordedRead<R> {
    async fn find_epoch(&mut self) -> Result<Epoch, StoreFault> {
        self.log.record("find_epoch");
        self.read.find_epoch().await
    }

    async fn find_accounts(&mut self, ids: &[AccountId]) -> Result<Vec<Account>, StoreFault> {
        self.log.record("find_accounts");
        self.read.find_accounts(ids).await
    }

    async fn find_account_state(
        &mut self,
        account: &AccountId,
    ) -> Result<AccountState, StoreFault> {
        self.log.record("find_account_state");
        self.read.find_account_state(account).await
    }

    async fn find_scopes(&mut self, keys: &[ScopeKey]) -> Result<Vec<ScopeHead>, StoreFault> {
        self.log.record("find_scopes");
        self.read.find_scopes(keys).await
    }

    async fn find_clock_floor(&mut self) -> Result<ClockFloor, StoreFault> {
        self.log.record("find_clock_floor");
        self.read.find_clock_floor().await
    }

    async fn read_boot_page(
        &mut self,
        scope: &ScopeKey,
        position: &BootPosition,
        budget: ByteCount,
    ) -> Result<FeedPage, StoreFault> {
        self.log.record("read_boot_page");
        self.read.read_boot_page(scope, position, budget).await
    }

    async fn holds_visible(
        &mut self,
        scope: &ScopeKey,
        types: &[&TypeDecl],
    ) -> Result<bool, StoreFault> {
        self.log.record("holds_visible");
        self.read.holds_visible(scope, types).await
    }

    async fn tally_visible(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
    ) -> Result<Tally, StoreFault> {
        self.log.record("tally_visible");
        self.read.tally_visible(scope, type_decl).await
    }

    async fn count_boot_rows(&mut self, scope: &ScopeKey, as_of: Seq) -> Result<u64, StoreFault> {
        self.log.record("count_boot_rows");
        self.read.count_boot_rows(scope, as_of).await
    }

    async fn read_live_page(
        &mut self,
        scope: &ScopeKey,
        after: &FeedMark,
        budget: ByteCount,
    ) -> Result<FeedPage, StoreFault> {
        self.log.record("read_live_page");
        self.read.read_live_page(scope, after, budget).await
    }

    async fn find_rows(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
    ) -> Result<Vec<Row>, StoreFault> {
        self.log.record("find_rows");
        self.read.find_rows(scope, type_decl).await
    }

    async fn find_rows_by_ids(
        &mut self,
        scope: &ScopeKey,
        type_decl: &TypeDecl,
        ids: &[RecordId],
    ) -> Result<Vec<Row>, StoreFault> {
        self.log.record("find_rows_by_ids");
        self.read.find_rows_by_ids(scope, type_decl, ids).await
    }

    async fn find_owned_rows(
        &mut self,
        owner: &AccountId,
        types: &[&TypeDecl],
    ) -> Result<OwnedRows, StoreFault> {
        self.log.record("find_owned_rows");
        self.read.find_owned_rows(owner, types).await
    }

    async fn find_rows_in_scopes(
        &mut self,
        scopes: &[ScopeKey],
        types: &[&TypeDecl],
    ) -> Result<OwnedRows, StoreFault> {
        self.log.record("find_rows_in_scopes");
        self.read.find_rows_in_scopes(scopes, types).await
    }

    async fn find_owned_by_ref(
        &mut self,
        owner: &AccountId,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> Result<BTreeMap<RowAddress, Row>, StoreFault> {
        self.log.record("find_owned_by_ref");
        self.read.find_owned_by_ref(owner, field, ids).await
    }
}

// Each command logged by name, then refused, or lost with the connection it ran on.
pub struct RecordedBeforePull {
    registry: Arc<Registry>,
    log: Arc<Log>,
    lost: bool,
}

impl RecordedBeforePull {
    pub fn new(registry: Arc<Registry>, log: Arc<Log>) -> Self {
        Self {
            registry,
            log,
            lost: false,
        }
    }

    pub fn with_lost_runs(self) -> Self {
        Self { lost: true, ..self }
    }
}

impl BeforePull for RecordedBeforePull {
    async fn run(
        &self,
        owner: &AccountId,
        scope: &ScopeRef,
        command: CommandId,
    ) -> Result<Admitted, CallError> {
        let name = self.registry.command(command).name();
        self.log.record(&format!("{name} for {} in {scope}", owner.as_str()));
        if self.lost {
            let report = AdapterReport::new("recorded", "the connection is gone");
            let cause = TransientCause::Connection(report);
            return Err(CallError::Transient(StoreFault::Transient(cause)));
        }

        let internal = Refusal::new(RefusalCode::Internal);
        Ok(Admitted::Answered(IntentResult::Refused(internal)))
    }
}

// The lines an action logs, each recorded in the log as `<level> <message> <field>=<value>…`.
struct RecordedLines {
    log: Arc<Log>,
}

impl RecordedLines {
    fn new(log: Arc<Log>) -> Self {
        Self { log }
    }
}

impl Subscriber for RecordedLines {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = Line(event.metadata().level().to_string());
        event.record(&mut line);
        self.log.record(&line.0);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

// One logged line as it is written, field by field.
struct Line(String);

impl Visit for Line {
    fn record_str(&mut self, field: &Field, value: &str) {
        let _ = write!(self.0, " {}={value}", field.name());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let _ = match field.name() {
            "message" => write!(self.0, " {value:?}"),
            name => write!(self.0, " {name}={value:?}"),
        };
    }
}
