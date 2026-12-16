use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::cut_store::Cuts;
use sync_conformance::families::protocol::injected;
use sync_conformance::families::sent::SentRequest;
use sync_conformance::names::{CorpusPath, EntryName};
use sync_conformance::stores::InMemory;
use sync_core::clock::EpochMs;
use sync_core::json::Json;
use sync_http::actions::Actions;
use sync_memory::credentials::MemoryCredentials;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::rules::ProbeRules;
use sync_server::actions::hello::Hello;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::push::{Push, PushLimits};
use sync_server::envelope::{Answer, Envelope, Received};
use sync_server::errors::{ActionFault, CredentialsFault};

use crate::{Sent, Served};

type ScriptEngine = CorpusEngine<'static, InMemory, ProbeRules, ProbeCommands, ProbeInverses>;

// One line's request as its script has it served: by the engine every line shares, at the line's time, for
// its account, its commits cut where it says.
struct LineActions {
    server: Arc<ScriptEngine>,
    server_now: EpochMs,
    credentials: MemoryCredentials,
    cuts: Cuts,
}

impl Actions for LineActions {
    fn server_now(&self) -> EpochMs {
        self.server_now
    }

    async fn envelope(&self, received: &Received<'_>) -> Result<Envelope, CredentialsFault> {
        let registry = self.server.engine().binding().registry();
        received.envelope(registry, &self.credentials).await
    }

    async fn hello(&self, received: &Received<'_>) -> Result<Answer, ActionFault> {
        let hello = Hello::new(self.server.engine().store(), &self.credentials);
        hello.run(received, self.server_now).await
    }

    async fn push(&self, received: &Received<'_>) -> Result<Answer, ActionFault> {
        let engine = self.server.engine();
        let session_replicas = MemorySessionReplicas::new();
        let push = Push::new(
            engine,
            &self.credentials,
            &session_replicas,
            PushLimits::new(),
        );

        self.server.wall().set(self.server_now);
        let pushed = push.run(received, self.server_now);
        engine.store().run(self.cuts.clone(), pushed).await.unwrap()
    }

    async fn pull(&self, received: &Received<'_>) -> Result<Answer, ActionFault> {
        let engine = self.server.engine();
        let pull = Pull::new(engine.store(), &self.credentials, engine, PullLimits::new());

        self.server.wall().set(self.server_now);
        pull.run(received, self.server_now).await
    }
}

async fn seeded(state: &Json) -> Arc<ScriptEngine> {
    Arc::new(CorpusEngine::probe(&InMemory, state, EpochMs::ZERO).await.unwrap())
}

#[tokio::test]
async fn every_transcript_is_answered_over_http1_as_it_is_in_process() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let mut served_by_file = BTreeMap::new();

    for name in ["hello", "join", "live", "pull", "push", "skew", "whole"] {
        let file = corpus.read(&CorpusPath::new(&format!("protocol/{name}.jsonl"))).unwrap();
        let mut lines = file.lines().unwrap();
        let (_, header) = lines.next().unwrap();
        let mut state = header.get("server").unwrap();
        let mut server = seeded(state).await;

        let mut answers = BTreeMap::new();
        for (line, entry) in lines {
            if let Some(endpoint) = entry.get("http").and_then(Json::as_str) {
                let request = SentRequest::new(entry).unwrap();
                let actions = LineActions {
                    server: Arc::clone(&server),
                    server_now: request.server_now(),
                    credentials: request.credentials().unwrap(),
                    cuts: injected(&file, line, entry).unwrap(),
                };
                let mut lines = request.headers();
                lines.push(("Sync-Schema", b"6"));
                let sent = match endpoint {
                    "hello" => Sent::get("/v1/sync/hello", lines),
                    "pull" => Sent::post("/v1/sync/pull", lines, request.body()),
                    "push" => Sent::post("/v1/sync/push", lines, request.body()),
                    endpoint => unreachable!("{endpoint} is no endpoint"),
                };

                let epoch = state.get("epoch").and_then(Json::as_str).unwrap();
                let answered = Served::http1(actions, epoch).await.ask_http1(&sent).await;
                answers.insert(EntryName::line(line, "response"), answered.json());
            }
            if let Some(loaded) = entry.get("server").and(entry.get("state")) {
                state = loaded;
                server = seeded(state).await;
            }
            if entry.get("end").is_some() {
                let clock = server.engine().clock().current();
                let state = server.state(clock).await.unwrap().to_json().unwrap();
                answers.insert(EntryName::line(line, "server"), state);
            }
        }

        let mut expected = file.expectations().unwrap();
        expected.retain(|entry, _| !entry.as_str().ends_with("frame"));
        let answered: BTreeMap<EntryName, &Json> =
            answers.iter().map(|(entry, answer)| (entry.clone(), answer)).collect();
        assert_eq!(answered, expected, "protocol/{name}.jsonl");
        served_by_file.insert(name, answers.len());
    }

    assert_eq!(
        served_by_file,
        BTreeMap::from([
            ("hello", 6),
            ("join", 5),
            ("live", 9),
            ("pull", 9),
            ("push", 17),
            ("skew", 4),
            ("whole", 14),
        ])
    );
}
