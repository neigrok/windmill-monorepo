#![cfg(test)]

#[path = "../support/database.rs"]
mod database;
mod races;

use std::future::Future;
use std::hint;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_conformance::families::sent::SentIntent;
use sync_conformance::postgres::InPostgres;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_core::seq::IntentNumber;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::credentials::MemoryCredentials;
use sync_memory::gates::MemoryKeyHash;
use sync_memory::state::ServerState;
use sync_memory::store::MemoryStore;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::postgres::MIGRATOR;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::admission::gates::Gates;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::client::ClientAddress;
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::envelope::Received;
use sync_server::live::hub::{LiveHub, LiveLimits};
use sync_server::live::inbox::Inbox;
use sync_server::live::outbox::{CloseReason, Outbox};
use sync_server::live::subscriber::Subscriber;
use sync_server::ports::clock::Clock;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::Origin;
use sync_server::ports::publisher::Publisher;
use sync_server::ports::store::{Epoch, Store};
use sync_server::runtimes::TokioRuntime;

type Served<S> = Engine<
    S,
    ProbeRules,
    ProbeCommands,
    ProbeInverses,
    ProbeElsewhere,
    ProbeProjection,
    TokioRuntime,
>;

// The probe's engine publishing into a live hub, with John Doe and Jane Doe signed in.
pub(crate) struct LiveServer<S> {
    engine: Served<S>,
    hub: Arc<LiveHub>,
    credentials: MemoryCredentials,
    replicas: AtomicU64,
}

// One connection's socket in its three parts, the subscriber for as long as it is open.
pub(crate) struct Connection {
    pub(crate) inbox: Inbox,
    pub(crate) subscriber: Option<Subscriber>,
    pub(crate) outbox: Outbox,
}

impl LiveServer<MemoryStore<MemoryProbeTables>> {
    pub(crate) fn in_memory(limits: LiveLimits) -> Self {
        let binding = ProbeBinding::new().unwrap();
        let store = Self::accounts(&binding).into_store();
        Self::over(store, binding, limits)
    }
}

impl LiveServer<PgStore> {
    pub(crate) async fn in_postgres(options: PgConnectOptions, limits: LiveLimits) -> Self {
        let binding = ProbeBinding::new().unwrap();
        let pool = PgPoolOptions::new().max_connections(5);
        let store = PgStore::new(options, pool, Arc::clone(binding.registry()));
        migrate(store.pool()).await.unwrap();
        MIGRATOR.run(store.pool()).await.unwrap();

        let accounts = Self::accounts(&binding).store().snapshot().unwrap();
        InPostgres::fill(store.maintain().await.unwrap(), &accounts).await.unwrap();
        Self::over(store, binding, limits)
    }
}

impl<S: Store<ProductStorage: ProbeTables> + 'static> LiveServer<S> {
    fn accounts(binding: &ProbeBinding) -> ServerState<MemoryProbeTables> {
        let state = br#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0},
            "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}}}"#;
        let registry = Arc::clone(binding.registry());
        ServerState::seeded(&Json::parse(state).unwrap(), registry).unwrap()
    }

    fn over(store: S, binding: ProbeBinding, limits: LiveLimits) -> Self {
        let clock = *Self::accounts(&binding).clock();
        let wall = Arc::new(MemoryClock::new(EpochMs::new(1_000_000).unwrap()));
        let hub = LiveHub::new(Arc::clone(&wall) as Arc<dyn Clock>).with_limits(limits);
        let hub = Arc::new(hub);

        let mut credentials = MemoryCredentials::new(Arc::clone(&wall) as Arc<dyn Clock>);
        for name in ["Jane Doe", "John Doe"] {
            let token = name.replace(' ', "-");
            let account = AccountId::new(name).unwrap();
            let never = EpochMs::new(Number::MAX_SAFE_COUNT).unwrap();
            let session = Session::new(SessionId::new(&token), account, never);
            credentials = credentials.with_session(&token, session);
        }

        let engine = Engine::new(
            ServedStore::new(store, Epoch::new("Epoch one").unwrap()),
            binding.into_binding(),
            EngineClock::new(clock, wall),
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::clone(&hub) as Arc<dyn Publisher>,
            TokioRuntime::new(),
        );
        Self {
            engine: engine.unwrap(),
            hub,
            credentials,
            replicas: AtomicU64::new(0),
        }
    }

    pub(crate) fn hub(&self) -> &Arc<LiveHub> {
        &self.hub
    }

    pub(crate) fn store(&self) -> &S {
        self.engine.store()
    }

    pub(crate) async fn connect(&self, name: &str) -> Connection {
        let bearer = format!("Bearer {}", name.replace(' ', "-"));
        let headers = [("Authorization", bearer.as_bytes())];
        let received = Received::new(Some("1000"), &headers, &[]);

        let nearby = ClientAddress::new(Ipv4Addr::LOCALHOST.into());
        let open = OpenLive::new(self.engine.store(), &self.credentials, &self.hub);
        match open.run(&received, nearby, EpochMs::ZERO).await.unwrap() {
            Upgrade::Open(inbox, subscriber, outbox) => Connection {
                inbox,
                subscriber: Some(subscriber),
                outbox,
            },
            Upgrade::Refused(_) => panic!("{name} is signed in"),
        }
    }

    // One intent the server makes for the account: the seq it was committed at.
    pub(crate) async fn commit(&self, name: &str, scope: &str, delta: &str) -> u64 {
        self.admit(name, &Origin::Server { request: None }, scope, delta).await
    }

    // One intent from a replica of the account's that sends nothing else.
    pub(crate) async fn push(&self, name: &str, scope: &str, delta: &str) -> u64 {
        let replica = format!("rp_{:032x}", self.replicas.fetch_add(1, Ordering::SeqCst));
        let origin = Origin::Replica {
            replica: ReplicaId::new(&replica).unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        self.admit(name, &origin, scope, delta).await
    }

    async fn admit(&self, name: &str, origin: &Origin, scope: &str, delta: &str) -> u64 {
        let account = AccountId::new(name).unwrap();
        let intent = format!(r#"{{"scope": "{scope}", "d": [{delta}]}}"#);
        let intent = Json::parse(intent.as_bytes()).unwrap();

        let admitted = SentIntent::new(&account, origin, &intent).admit(&self.engine).await;
        match admitted.unwrap() {
            Admitted::Answered(IntentResult::Ok { seq, .. }) => seq.get(),
            Admitted::Answered(IntentResult::Refused(refusal)) => {
                panic!("{scope} refuses {delta}: {refusal:?}")
            }
            Admitted::Stored(_) => unreachable!("the intent is sent once"),
        }
    }

    // A change of John Doe's product scope.
    pub(crate) async fn score_day(&self, day: &str) -> u64 {
        let day = format!(
            r#"{{"t": "day", "id": "{day}", "life": ["alive", null], "f": {{"score": [5, null]}}}}"#
        );
        self.commit("John Doe", "self/probe", &day).await
    }

    pub(crate) async fn create_tree(&self, name: &str, tree: &str) {
        let board = format!(
            r#"{{"t": "board", "id": "{tree}", "born": "1000:0:r_aaaaaaaaaaaa",
                "life": ["alive", "1000:0:r_aaaaaaaaaaaa"]}}"#
        );
        self.push(name, "self/probe", &board).await;
    }

    pub(crate) async fn kill_tree(&self, name: &str, tree: &str) {
        let board = format!(
            r#"{{"t": "board", "id": "{tree}", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", null]}}"#
        );
        self.commit(name, "self/probe", &board).await;
    }

    // A change of the account's overlay of the tree.
    pub(crate) async fn mark_tree(&self, name: &str, tree: &str) {
        let mark = r#"{"t": "mark", "id": "oak", "f": {"done": [true, "1000:0:r_aaaaaaaaaaaa"]}}"#;
        self.push(name, &format!("self/overlay/{tree}"), mark).await;
    }

    // A change of the tree, with who may read it from then on.
    pub(crate) async fn show_tree(&self, name: &str, tree: &str, visibility: &str) -> u64 {
        let meta = format!(
            r#"{{"t": "meta", "id": "meta", "f": {{"visibility": ["{visibility}", null]}}}}"#
        );
        self.commit(name, &format!("tree/{tree}"), &meta).await
    }

    pub(crate) async fn rename_tree(&self, name: &str, tree: &str, title: &str) -> u64 {
        let meta = format!(r#"{{"t": "meta", "id": "meta", "f": {{"title": ["{title}", null]}}}}"#);
        self.commit(name, &format!("tree/{tree}"), &meta).await
    }
}

impl Connection {
    pub(crate) async fn follow<S: Store>(&mut self, store: &S, scopes: &[String]) {
        let scopes: Vec<String> = scopes.iter().map(|scope| format!("{scope:?}")).collect();
        let sub = format!(r#"{{"op":"sub","scopes":[{}]}}"#, scopes.join(","));
        self.inbox.receive(sub.as_bytes());

        if let Some(subscriber) = self.subscriber.take() {
            self.subscriber = subscriber.carry_out_next(store).await;
        }
    }

    // Every frame waiting for it, each by its op, scope and seq.
    pub(crate) fn drain(&mut self) -> Vec<String> {
        let mut frames = Vec::new();
        while let Some(frame) = Self::shown(self.outbox.take()).unwrap() {
            frames.push(frame);
        }
        frames
    }

    // Reads one frame each `pace` until `finished` is said, and then to the end: each frame, and why it
    // closed if it did.
    pub(crate) fn read_until(&mut self, finished: &AtomicBool, pace: Duration) -> Vec<String> {
        let mut frames = Vec::new();
        loop {
            let is_last = finished.load(Ordering::SeqCst);
            match Self::shown(self.outbox.take()) {
                Ok(Some(frame)) => {
                    frames.push(frame);
                    Race::spin(Instant::now() + pace);
                }
                Ok(None) if is_last => return frames,
                Ok(None) => hint::spin_loop(),
                Err(reason) => {
                    frames.push(reason.name().to_string());
                    return frames;
                }
            }
        }
    }

    pub(crate) fn shown(
        taken: Result<Option<Canonical>, CloseReason>,
    ) -> Result<Option<String>, CloseReason> {
        let Some(text) = taken? else {
            return Ok(None);
        };

        let frame = Json::parse(text.as_str().as_bytes()).unwrap();
        let member = |name| frame.get(name).and_then(Json::as_str).unwrap_or_default();
        let shown = format!("{} {}", member("op"), member("scope"));
        let seq = frame.get("seq").and_then(Json::as_number).and_then(Number::safe_count);
        Ok(Some(match seq {
            Some(seq) => format!("{shown} {seq}"),
            None => shown,
        }))
    }
}

// Two racers round by round: the second starts after the first by more each time, from at once to past the end
// of what it races, as long as that took the round before.
pub(crate) struct Race {
    rounds: u32,
    took: Duration,
}

impl Race {
    pub(crate) fn new() -> Self {
        Self {
            rounds: 0,
            took: Duration::ZERO,
        }
    }

    pub(crate) async fn run<A: Send + 'static, B>(
        &mut self,
        first: impl Future<Output = A> + Send + 'static,
        second: impl Future<Output = B>,
    ) -> (A, B) {
        let begun = Instant::now();
        let first = tokio::spawn(async move { (first.await, begun.elapsed()) });

        Self::spin(begun + self.took * (self.rounds % 16) / 10);
        let second = second.await;
        let (first, took) = first.await.unwrap();
        self.took = took;
        self.rounds += 1;
        (first, second)
    }

    // How long the first racer took the round before.
    pub(crate) fn took(&self) -> Duration {
        self.took
    }

    // Holds this thread, as no timer is fine enough: the first racer runs on another.
    pub(crate) fn spin(until: Instant) {
        while Instant::now() < until {
            hint::spin_loop();
        }
    }
}
