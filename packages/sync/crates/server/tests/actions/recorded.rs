use std::fmt::{self, Write};
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, CommandId, RecordId, ScopeKey, ScopeRef, TypeId};
use sync_core::limits::ByteCount;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_memory::store::finished;
use sync_server::errors::{AdapterReport, StoreFault, TransientCause};
use sync_server::ports::before_pull::BeforePull;
use sync_server::ports::clock::ClockFloor;
use sync_server::ports::store::{
    Account, BootPosition, Epoch, FeedMark, FeedPage, ReadTransaction, ScopeHead, Store, Tally,
};
use sync_server::refusal::Refusal;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber, dispatcher, subscriber};

// What a test sees of the store, the beforePull seam and the log, in order: each transaction opened, each
// read of a snapshot and its closing, each command run and each line logged.
#[derive(Default)]
pub struct Log {
    events: Mutex<Vec<String>>,
}

impl Log {
    // Runs an action to its end, its every line recorded. All actions run here: `tracing` keeps a callsite
    // off for the whole process once a thread without a subscriber is the first to reach it.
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

pub struct RecordedStore<S> {
    store: S,
    log: Arc<Log>,
    lost_write: Option<usize>,
}

impl<S> RecordedStore<S> {
    pub fn new(store: S, log: Arc<Log>) -> Self {
        Self {
            store,
            log,
            lost_write: None,
        }
    }

    // Its k-th write transaction finds the connection gone.
    pub fn with_lost_write(self, k: usize) -> Self {
        Self {
            lost_write: Some(k),
            ..self
        }
    }
}

impl<S: Store> Store for RecordedStore<S> {
    type Write = S::Write;
    type Read = RecordedRead<S::Read>;

    fn registry(&self) -> &Arc<Registry> {
        self.store.registry()
    }

    async fn write(&self) -> Result<Self::Write, StoreFault> {
        self.log.record_opening("write");
        let writes = self.log.events().iter().filter(|event| *event == "write").count();
        if self.lost_write == Some(writes) {
            let report = AdapterReport::new("recorded", "the connection is gone");
            return Err(StoreFault::Transient(TransientCause::Connection(report)));
        }
        self.store.write().await
    }

    async fn read(&self) -> Result<Self::Read, StoreFault> {
        let read = self.store.read().await?;
        self.log.record_opening("open");
        Ok(RecordedRead::new(read, Arc::clone(&self.log)))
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
        types: &[TypeId],
    ) -> Result<bool, StoreFault> {
        self.log.record("holds_visible");
        self.read.holds_visible(scope, types).await
    }

    async fn tally_visible(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> Result<Tally, StoreFault> {
        self.log.record("tally_visible");
        self.read.tally_visible(scope, type_id).await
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
        type_id: TypeId,
    ) -> Result<Vec<Row>, StoreFault> {
        self.log.record("find_rows");
        self.read.find_rows(scope, type_id).await
    }

    async fn find_rows_by_ids(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
        ids: &[RecordId],
    ) -> Result<Vec<Row>, StoreFault> {
        self.log.record("find_rows_by_ids");
        self.read.find_rows_by_ids(scope, type_id, ids).await
    }
}

// The beforePull seam as a test sees it: each command logged by name, answered as the placeholder does.
pub struct RecordedBeforePull {
    registry: Arc<Registry>,
    log: Arc<Log>,
    answer: Result<(), Refusal>,
}

impl RecordedBeforePull {
    pub fn new(registry: Arc<Registry>, log: Arc<Log>, answer: Result<(), Refusal>) -> Self {
        Self {
            registry,
            log,
            answer,
        }
    }
}

impl BeforePull for RecordedBeforePull {
    async fn run(
        &self,
        owner: &AccountId,
        scope: &ScopeRef,
        command: CommandId,
        _server_now: EpochMs,
    ) -> Result<(), Refusal> {
        let name = self.registry.command(command).name();
        self.log.record(&format!("{name} for {} in {scope}", owner.as_str()));
        self.answer.clone()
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
