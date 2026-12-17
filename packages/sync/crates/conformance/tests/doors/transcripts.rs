use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::cut_store::Cuts;
use sync_conformance::families::protocol::injected;
use sync_conformance::families::sent::SentRequest;
use sync_conformance::names::{CorpusPath, EntryName};
use sync_conformance::stores::InMemory;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_http::actions::Actions;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::rules::ProbeRules;
use sync_server::actions::hello::Hello;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::push::{Push, PushLimits};
use sync_server::client::ClientAddress;
use sync_server::envelope::{Answer, Envelope, Received};
use sync_server::errors::{ActionFault, CredentialsFault};
use sync_server::live::subscriber::Subscriber;
use sync_server::ports::principal::{Session, SessionId};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

use crate::{Sent, Served};

pub(crate) type ScriptEngine =
    CorpusEngine<'static, InMemory, ProbeRules, ProbeCommands, ProbeInverses>;

// One line's request as its script has it served: by the engine every line shares, at the line's time, for
// its account, its commits cut where it says. A live socket is on the hub the engine publishes to.
pub(crate) struct LineActions {
    server: Arc<ScriptEngine>,
    server_now: EpochMs,
    credentials: MemoryCredentials,
    cuts: Cuts,
}

impl LineActions {
    pub(crate) fn new(
        server: &Arc<ScriptEngine>,
        server_now: EpochMs,
        credentials: MemoryCredentials,
        cuts: Cuts,
    ) -> Self {
        Self {
            server: Arc::clone(server),
            server_now,
            credentials,
            cuts,
        }
    }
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

    async fn open_live(
        &self,
        received: &Received<'_>,
        address: ClientAddress,
    ) -> Result<Upgrade, ActionFault> {
        let open_live = OpenLive::new(
            self.server.engine().store(),
            &self.credentials,
            self.server.hub(),
        );
        open_live.run(received, address, self.server_now).await
    }

    async fn carry_out(&self, subscriber: Subscriber) {
        subscriber.run(self.server.engine().store()).await;
    }
}

// A device's live socket over the doors, signed in for as long as its script runs: what it follows it asks
// for as a client does, and what it is sent waits here until a line delivers it.
struct SocketDevice {
    socket: WebSocketStream<TcpStream>,
    sent: VecDeque<Json>,
}

impl SocketDevice {
    async fn open(server: &Arc<ScriptEngine>, account: &str, epoch: &str) -> Self {
        let never = EpochMs::new(Number::MAX_SAFE_COUNT).unwrap();
        let account = AccountId::new(account).unwrap();
        let session = Session::new(SessionId::new("s_device"), account, never);
        let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(EpochMs::ZERO)));
        let credentials = credentials.with_session("corpus-device", session);
        let actions = LineActions::new(server, EpochMs::ZERO, credentials, Cuts::new());

        let served = Served::http1(actions, epoch).await;
        let socket = served.open_live(&[("Authorization", b"Bearer corpus-device")]).await;
        Self {
            socket,
            sent: VecDeque::new(),
        }
    }

    // Its sub is carried out before the pull it comes with, as in process: a tree no one holds is asked
    // for behind it, and its `not-found` comes once both are.
    async fn follow(&mut self, scopes: &[&Json]) {
        let scopes: Vec<&str> = scopes.iter().map(|scope| scope.as_str().unwrap()).collect();
        let sub = format!(r#"{{"op":"sub","scopes":{scopes:?}}}"#);
        self.socket.send(Message::text(sub)).await.unwrap();

        let nowhere = r#"{"op":"sub","scopes":["tree/b_ffffffff"]}"#;
        self.socket.send(Message::text(nowhere)).await.unwrap();
        self.read_until("not-found", Some("tree/b_ffffffff")).await;
    }

    // The frame a script delivers as `expected`, of those sent by now: one it loses on the way it leaves
    // out, and that is always a change of the same scope at an earlier seq.
    async fn delivered(&mut self, expected: &Json) -> Json {
        self.socket.send(Message::text(r#"{"op":"ping"}"#)).await.unwrap();
        self.read_until("pong", None).await;

        let place = |frame: &Json| {
            let scope = frame.get("scope").and_then(Json::as_str).map(str::to_string);
            let seq = frame.get("seq").and_then(Json::as_number).and_then(Number::safe_count);
            (scope, seq)
        };
        let (expected_scope, expected_seq) = place(expected);
        while let Some(frame) = self.sent.pop_front() {
            let (scope, seq) = place(&frame);
            let lost = scope == expected_scope && seq.is_some() && seq < expected_seq;
            if !lost {
                return frame;
            }
        }
        Json::String("no frame".into())
    }

    // What it was sent by now that no line delivered.
    async fn undelivered(&mut self) -> Vec<Json> {
        self.socket.send(Message::text(r#"{"op":"ping"}"#)).await.unwrap();
        self.read_until("pong", None).await;
        self.sent.drain(..).collect()
    }

    // Keeps every frame up to the first of this op and scope, which it reads past.
    async fn read_until(&mut self, op: &str, scope: Option<&str>) {
        loop {
            let Some(Ok(Message::Text(text))) = self.socket.next().await else {
                panic!("a device's socket ended before its {op}");
            };
            let frame = Json::parse(text.as_bytes()).unwrap();
            let member = |name| frame.get(name).and_then(Json::as_str);
            if member("op") == Some(op) && member("scope") == scope {
                return;
            }
            self.sent.push_back(frame);
        }
    }
}

pub(crate) async fn seeded(state: &Json) -> Arc<ScriptEngine> {
    Arc::new(CorpusEngine::probe(&InMemory, state, EpochMs::ZERO).await.unwrap())
}

#[tokio::test]
async fn every_transcript_is_answered_over_http1_and_its_frames_sent_over_live_sockets_as_in_process()
 {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let mut served_by_file = BTreeMap::new();

    for name in ["hello", "join", "live", "pull", "push", "skew", "whole"] {
        let file = corpus.read(&CorpusPath::new(&format!("protocol/{name}.jsonl"))).unwrap();
        let mut lines = file.lines().unwrap();
        let (_, header) = lines.next().unwrap();
        let mut state = header.get("server").unwrap();
        let mut server = seeded(state).await;

        let delivered = file.lines().unwrap().filter(|(_, entry)| entry.get("frame").is_some());
        let live: Vec<&str> =
            delivered.filter_map(|(_, entry)| entry.get("device").and_then(Json::as_str)).collect();
        let mut devices: BTreeMap<&str, SocketDevice> = BTreeMap::new();

        let mut answers = BTreeMap::new();
        for (line, entry) in lines {
            let device =
                entry.get("device").and_then(Json::as_str).filter(|name| live.contains(name));
            if let Some(endpoint) = entry.get("http").and_then(Json::as_str) {
                if let (Some(name), "pull") = (device, endpoint) {
                    let epoch = state.get("epoch").and_then(Json::as_str).unwrap();
                    let account = entry.get("account").and_then(Json::as_str).unwrap();
                    if !devices.contains_key(name) {
                        devices.insert(name, SocketDevice::open(&server, account, epoch).await);
                    }

                    let scopes = entry.get("request").and_then(|request| request.get("scopes"));
                    let scopes = scopes.and_then(Json::as_array).unwrap();
                    let scopes: Vec<&Json> =
                        scopes.iter().filter_map(|scope| scope.get("scope")).collect();
                    devices.get_mut(name).unwrap().follow(&scopes).await;
                }

                let request = SentRequest::new(entry).unwrap();
                let actions = LineActions::new(
                    &server,
                    request.server_now(),
                    request.credentials().unwrap(),
                    injected(&file, line, entry).unwrap(),
                );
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
            if let Some(frame) = entry.get("frame") {
                let device = devices.get_mut(device.unwrap()).unwrap();
                answers.insert(
                    EntryName::line(line, "frame"),
                    device.delivered(frame).await,
                );
            }
            if let Some(loaded) = entry.get("server").and(entry.get("state")) {
                state = loaded;
                server = seeded(state).await;
            }
            if entry.get("end").is_some() {
                let clock = server.engine().clock().current();
                let state = server.state(clock).await.unwrap().to_json().unwrap();
                answers.insert(EntryName::line(line, "server"), state);

                for device in devices.values_mut() {
                    for frame in device.undelivered().await {
                        answers.insert(EntryName::line(line, "undelivered"), frame);
                    }
                }
            }
        }

        let expected = file.expectations().unwrap();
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
            ("live", 14),
            ("pull", 9),
            ("push", 17),
            ("skew", 4),
            ("whole", 14),
        ])
    );
}
