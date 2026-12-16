use sync_core::clock::EpochMs;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::Json;
use sync_memory::errors::StateError;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::actions::hello::Hello;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::push::{Push, PushLimits};
use sync_server::envelope::Received;
use sync_server::ports::publisher::Frame;
use sync_server::ports::store::Store;

use crate::families::corpus_engine::CorpusEngine;
use crate::families::cut_store::Cuts;
use crate::families::sent::SentRequest;
use crate::stores::CorpusStore;

// An engine started over one state in a corpus store: each request finds what the last one left there.
pub struct ProbeServer<'c, C: CorpusStore<MemoryProbeTables>> {
    started: CorpusEngine<'c, C, ProbeRules, ProbeCommands, ProbeInverses>,
    version: String,
}

impl<'c, C> ProbeServer<'c, C>
where
    C: CorpusStore<MemoryProbeTables, Store: Store<Write: ProbeTables>>,
{
    pub async fn new(stores: &'c C, state: &Json) -> Result<Self, StateError> {
        let started = CorpusEngine::probe(stores, state, EpochMs::ZERO).await?;
        let version = started.engine().binding().registry().version().to_string();
        Ok(Self { started, version })
    }

    // The state its requests left, as the corpus writes one.
    pub async fn state(&self) -> Result<Json, StateError> {
        let clock = self.started.engine().clock().current();
        self.started.state(clock).await?.to_json()
    }

    // Each push is a session of its own, which has brought no replica yet.
    pub async fn push(
        &self,
        sent: &SentRequest<'_>,
        limits: PushLimits,
        cuts: Cuts,
    ) -> Result<Json, &'static str> {
        let engine = self.started.engine();
        let credentials = sent.credentials()?;
        let session_replicas = MemorySessionReplicas::new();
        let push = Push::new(engine, &credentials, &session_replicas, limits);

        self.started.wall().set(sent.server_now());
        let headers = sent.headers();
        let received = Received::new(Some(&self.version), &headers, sent.body());
        let pushed = engine.store().run(cuts, push.run(&received, sent.server_now())).await;

        SentRequest::response(pushed.ok_or("a push crashed, which no push of the corpus does")?)
    }

    // Its beforePull commands run through the engine that serves it.
    pub async fn pull(
        &self,
        sent: &SentRequest<'_>,
        limits: PullLimits,
    ) -> Result<Json, &'static str> {
        let engine = self.started.engine();
        let credentials = sent.credentials()?;
        let pull = Pull::new(engine.store(), &credentials, engine, limits);

        self.started.wall().set(sent.server_now());
        let headers = sent.headers();
        let received = Received::new(Some(&self.version), &headers, sent.body());

        SentRequest::response(pull.run(&received, sent.server_now()).await)
    }

    pub async fn hello(&self, sent: &SentRequest<'_>) -> Result<Json, &'static str> {
        let credentials = sent.credentials()?;
        let hello = Hello::new(self.started.engine().store(), &credentials);

        let headers = sent.headers();
        let received = Received::new(Some(&self.version), &headers, sent.body());

        SentRequest::response(hello.run(&received, sent.server_now()).await)
    }

    // Its requests' live events in order: `{key, frame}` for a change, `{key, dead: true}` for a death.
    pub fn live(&self) -> Result<Json, &'static str> {
        let mut published = ObjectWriter::new();
        let mut events = published.array("live");
        for frame in &self.started.frames() {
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
