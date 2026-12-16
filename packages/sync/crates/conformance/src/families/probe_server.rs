use std::sync::Arc;

use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::Json;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::credentials::MemoryCredentials;
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_memory::state::ServerState;
use sync_memory::store::{MemoryStore, finished};
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::actions::hello::Hello;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::push::{Push, PushLimits};
use sync_server::admission::gates::Gates;
use sync_server::engine::{Engine, EngineClock};
use sync_server::envelope::Received;
use sync_server::ports::clock::Clock;
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::runtimes::InlineRuntime;

use crate::families::cut_store::{CutStore, Cuts};
use crate::families::sent::SentRequest;

// The probe's server as the corpus drives it: one state, and an engine started over it for each request,
// so each is served at the time its entry names.
pub struct ProbeServer {
    state: Json,
    frames: Vec<Frame>,
}

impl ProbeServer {
    pub fn new(state: &Json) -> Self {
        Self {
            state: state.clone(),
            frames: Vec::new(),
        }
    }

    // The state the last request left, as the corpus writes one.
    pub fn state(&self) -> &Json {
        &self.state
    }

    pub fn push(
        &mut self,
        sent: &SentRequest<'_>,
        limits: PushLimits,
        cuts: Cuts,
    ) -> Result<Json, &'static str> {
        let started = StartedProbe::new(&self.state, sent)?;
        started.engine.store().cut(cuts);

        let session_replicas = MemorySessionReplicas::new();
        let push = Push::new(
            &started.engine,
            &started.credentials,
            &session_replicas,
            limits,
        );
        let headers = sent.headers();
        let received = Received::new(Some(&started.version), &headers, sent.body());
        let answer = finished(push.run(&received, sent.server_now()));

        (self.state, self.frames) = started.stop()?;
        SentRequest::response(answer)
    }

    // Its beforePull commands run through the engine that serves it.
    pub fn pull(
        &mut self,
        sent: &SentRequest<'_>,
        limits: PullLimits,
    ) -> Result<Json, &'static str> {
        let started = StartedProbe::new(&self.state, sent)?;

        let engine = &started.engine;
        let pull = Pull::new(engine.store(), &started.credentials, engine, limits);
        let headers = sent.headers();
        let received = Received::new(Some(&started.version), &headers, sent.body());
        let answer = finished(pull.run(&received, sent.server_now()));

        (self.state, self.frames) = started.stop()?;
        SentRequest::response(answer)
    }

    pub fn hello(&mut self, sent: &SentRequest<'_>) -> Result<Json, &'static str> {
        let started = StartedProbe::new(&self.state, sent)?;

        let hello = Hello::new(started.engine.store(), &started.credentials);
        let headers = sent.headers();
        let received = Received::new(Some(&started.version), &headers, sent.body());
        let answer = finished(hello.run(&received, sent.server_now()));

        (self.state, self.frames) = started.stop()?;
        SentRequest::response(answer)
    }

    // The last request's live events, in the order it published them: `{key, frame}` for a change,
    // `{key, dead: true}` for a death.
    pub fn live(&self) -> Result<Json, &'static str> {
        let mut published = ObjectWriter::new();
        let mut events = published.array("live");
        for frame in &self.frames {
            let mut event = events.object();
            match frame {
                Frame::Change {
                    scope,
                    epoch,
                    seq,
                    digest,
                    open: _,
                    rows,
                } => {
                    let mut change = event.object("frame");
                    change.str("digest", &digest.to_string());
                    change.str("epoch", epoch.as_str());
                    change.str("op", "change");
                    if let Some(rows) = rows {
                        let rows = Canonical::parse(rows.as_bytes());
                        let rows = rows.map_err(|_| "a frame's rows are not canonical JSON")?;
                        change.canonical("rows", &rows);
                    }
                    change.str("scope", &scope.place().reference().to_string());
                    change.count("seq", seq.get());
                    event.str("key", &scope.to_string());
                }
                Frame::Death {
                    scope,
                    tree_owner: _,
                } => {
                    event.bool("dead", true);
                    event.str("key", &scope.to_string());
                }
            }
        }

        let published = Json::parse(published.finish().as_str().as_bytes());
        let published = published.map_err(|_| "the frames are not JSON")?;
        published.get("live").cloned().ok_or("the frames are no list")
    }
}

// The engine over a seeded state, its wall clock at the time one request is served, and the sessions
// that request's credential resolves in.
struct StartedProbe {
    engine: Engine<
        CutStore<MemoryStore<MemoryProbeTables>>,
        ProbeRules,
        ProbeCommands,
        ProbeInverses,
        ProbeElsewhere,
        ProbeProjection,
        InlineRuntime,
    >,
    publisher: Arc<MemoryPublisher>,
    credentials: MemoryCredentials,
    version: String,
}

impl StartedProbe {
    fn new(state: &Json, sent: &SentRequest<'_>) -> Result<Self, &'static str> {
        let probe = ProbeBinding::new().map_err(|_| "the probe does not bind")?;
        let registry = Arc::clone(probe.registry());
        let seeded = ServerState::<MemoryProbeTables>::seeded(state, Arc::clone(&registry));
        let seeded = seeded.map_err(|_| "the probe's state does not seed")?;

        let wall = Arc::new(MemoryClock::new(sent.server_now()));
        let clock = EngineClock::new(*seeded.clock(), Arc::clone(&wall) as Arc<dyn Clock>);
        let publisher = Arc::new(MemoryPublisher::new());
        let engine = Engine::new(
            CutStore::new(seeded.into_store(), wall),
            probe.into_binding(),
            clock,
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::clone(&publisher) as Arc<dyn Publisher>,
            InlineRuntime::new(),
        );

        Ok(Self {
            engine: engine.map_err(|_| "the store is not the probe's")?,
            publisher,
            credentials: sent.credentials()?,
            version: registry.version().to_string(),
        })
    }

    // The state it leaves and the frames it published.
    fn stop(self) -> Result<(Json, Vec<Frame>), &'static str> {
        let registry = Arc::clone(self.engine.binding().registry());
        let clock = self.engine.clock().current();
        let tables = self.engine.store().store().snapshot();
        let tables = tables.map_err(|_| "the store gives no snapshot after the request")?;

        let state = ServerState::new(MemoryStore::new(registry, tables), clock).dump();
        let state = state.map_err(|_| "the state after the request does not dump")?;
        let state = Json::parse(state.as_str().as_bytes());
        let state = state.map_err(|_| "the state after the request is not JSON")?;
        Ok((state, self.publisher.frames()))
    }
}
