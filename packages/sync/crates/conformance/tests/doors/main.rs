#![cfg(test)]

#[path = "../support/database.rs"]
mod database;
mod envelope;
mod live;
mod pools;
mod receipts;
mod transcripts;

use std::net::{Ipv4Addr, SocketAddr};
use std::num::NonZeroUsize;
use std::sync::Arc;

use axum::http::{HeaderName, HeaderValue, Method, Request};
use axum::{Extension, Router};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::service::TowerToHyperService;
use sync_core::clock::EpochMs;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_http::actions::{Actions, EngineActions};
use sync_http::connections::Connections;
use sync_http::doors::Doors;
use sync_http::head::{AddressSource, Peer};
use sync_http::live::handshake::Origins;
use sync_http::live::sockets::LiveSockets;
use sync_http::places::ConnectionPlaces;
use sync_http::routes::router;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::credentials::MemoryCredentials;
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_memory::state::ServerState;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::admission::gates::Gates;
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::live::hub::LiveHub;
use sync_server::ports::product::NothingElsewhere;
use sync_server::ports::store::{Epoch, Store};
use sync_server::runtimes::TokioRuntime;
use sync_server::threads::EngineThreads;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;

type ProbeEngine<S> = Engine<
    S,
    ProbeRules,
    ProbeCommands,
    ProbeInverses,
    NothingElsewhere,
    ProbeProjection,
    TokioRuntime,
>;

// A server of the probe with nothing in it but the two accounts its tests sign in.
fn state(binding: &ProbeBinding) -> ServerState<MemoryProbeTables> {
    let state = br#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0},
        "accounts": {"A": {"name": "John Doe"}, "B": {"name": "Jane Doe"}}}"#;
    let registry = Arc::clone(binding.registry());
    ServerState::seeded(&Json::parse(state).unwrap(), registry).unwrap()
}

fn probe_engine<S: Store<ProductStorage: ProbeTables>>(
    store: S,
    binding: ProbeBinding,
    now: EpochMs,
) -> Arc<ProbeEngine<S>> {
    let clock = EngineClock::new(*state(&binding).clock(), Arc::new(MemoryClock::new(now)));
    let engine = Engine::new(
        ServedStore::new(store, Epoch::new("Epoch one").unwrap()),
        binding.into_binding(),
        clock,
        Gates::new(Arc::new(MemoryKeyHash::new())),
        Arc::new(MemoryEntropy::new()),
        Arc::new(MemoryPublisher::new()),
        TokioRuntime::new(),
    );
    Arc::new(engine.unwrap())
}

// The probe's service in memory, serving these sessions.
fn probe_in_memory(credentials: MemoryCredentials) -> impl Actions {
    let binding = ProbeBinding::new().unwrap();
    let reads = state(&binding).into_store();
    let store = state(&binding).into_store();

    let engine = probe_engine(store, binding, EpochMs::ZERO);
    let session_replicas = MemorySessionReplicas::new();
    let hub = Arc::new(LiveHub::new(Arc::new(MemoryClock::new(EpochMs::ZERO))));
    EngineActions::new(reads, engine, Arc::new(credentials), session_replicas, hub).unwrap()
}

// A request as its client writes it, but for what the version of HTTP it goes over adds.
struct Sent<'v> {
    method: Method,
    path: &'static str,
    lines: Vec<(&'v str, &'v [u8])>,
    body: &'v [u8],
}

impl<'v> Sent<'v> {
    fn get(path: &'static str, lines: Vec<(&'v str, &'v [u8])>) -> Self {
        Self {
            method: Method::GET,
            path,
            lines,
            body: &[],
        }
    }

    fn post(path: &'static str, lines: Vec<(&'v str, &'v [u8])>, body: &'v [u8]) -> Self {
        Self {
            method: Method::POST,
            path,
            lines,
            body,
        }
    }

    // Its bytes over HTTP/1.1, its body in two chunks cut in its middle.
    fn http1(&self) -> Vec<u8> {
        let mut bytes = format!("{} {} HTTP/1.1\r\n", self.method, self.path).into_bytes();
        bytes.extend(b"Host: localhost\r\nConnection: close\r\n");
        for (name, value) in &self.lines {
            bytes.extend([name.as_bytes(), b": ", value, b"\r\n"].concat());
        }
        if self.method == Method::GET {
            bytes.extend(b"\r\n");
            return bytes;
        }

        bytes.extend(b"Transfer-Encoding: chunked\r\n\r\n");
        let (first, second) = self.body.split_at(self.body.len() / 2);
        for chunk in [first, second].into_iter().filter(|chunk| !chunk.is_empty()) {
            bytes.extend(format!("{:x}\r\n", chunk.len()).as_bytes());
            bytes.extend([chunk, b"\r\n"].concat());
        }
        bytes.extend(b"0\r\n\r\n");
        bytes
    }
}

// What came back: its status, and its body, null where it has none.
#[derive(Debug, PartialEq)]
struct Answered {
    status: u16,
    body: Json,
}

impl Answered {
    fn new(status: u16, body: &[u8]) -> Self {
        Self {
            status,
            body: match body {
                [] => Json::Null,
                body => Json::parse(body).unwrap(),
            },
        }
    }

    // As a script writes one.
    fn json(&self) -> Json {
        let mut response = ObjectWriter::new();
        response.canonical("body", &Canonical::new(&self.body));
        response.count("status", self.status.into());
        Json::parse(response.finish().as_str().as_bytes()).unwrap()
    }

    // Its status, and whom it says it was served as: no one is `null`, and one that does not say, `-`.
    fn served(&self) -> String {
        let served = match self.body.get("as") {
            Some(account) => account.as_str().unwrap_or("null"),
            None => "-",
        };
        format!("{} {served}", self.status)
    }
}

// Doors on a port of their own, over HTTP/1.1 as a service serves them, or the same routes over HTTP/2.
struct Served {
    address: SocketAddr,
}

impl Served {
    fn doors(actions: impl Actions, epoch: &str, engine: &Arc<EngineThreads>) -> Router {
        router(Doors::new(
            actions,
            Arc::clone(engine),
            ByteCount::new(100_000_000),
            AddressSource::Peer,
            Origins::new(&[]),
            Epoch::new(epoch).unwrap(),
        ))
    }

    async fn http1(actions: impl Actions, epoch: &str) -> Self {
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let router = Self::doors(actions, epoch, &engine);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let connections = Connections::new(engine);
        task::spawn(connections.serve(listener, router, CancellationToken::new()));
        Self { address }
    }

    async fn http2(actions: impl Actions, epoch: &str) -> Self {
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let peer = Peer::new(Ipv4Addr::LOCALHOST.into());
        let sockets = Arc::new(LiveSockets::new());
        let router = Self::doors(actions, epoch, &engine).layer(Extension(peer));
        let place = ConnectionPlaces::new(1).take().unwrap();
        let router = router.layer(Extension(sockets)).layer(Extension(place));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        task::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let connection = hyper::server::conn::http2::Builder::new(TokioExecutor::new());
                let service = TowerToHyperService::new(router.clone());
                task::spawn(connection.serve_connection(TokioIo::new(stream), service));
            }
        });
        Self { address }
    }

    async fn ask_http1(&self, sent: &Sent<'_>) -> Answered {
        let mut stream = TcpStream::connect(self.address).await.unwrap();
        stream.write_all(&sent.http1()).await.unwrap();

        let mut bytes = Vec::new();
        let _reset = stream.read_to_end(&mut bytes).await;
        let end = bytes.windows(4).position(|window| window == b"\r\n\r\n").unwrap();
        let status = str::from_utf8(&bytes[9..12]).unwrap().parse().unwrap();
        Answered::new(status, &bytes[end + 4..])
    }

    // A live socket upgraded from HTTP/1.1, with these lines in its upgrade.
    async fn open_live(&self, lines: &[(&str, &[u8])]) -> WebSocketStream<TcpStream> {
        let stream = TcpStream::connect(self.address).await.unwrap();
        let url = format!("ws://{}/v1/sync/live?schema=6", self.address);
        let mut request = url.into_client_request().unwrap();
        for &(name, value) in lines {
            let name = HeaderName::from_bytes(name.as_bytes()).unwrap();
            request.headers_mut().insert(name, HeaderValue::from_bytes(value).unwrap());
        }

        let (socket, _switched) = tokio_tungstenite::client_async(request, stream).await.unwrap();
        socket
    }

    // None where HTTP/2 has no way to say the request: a field name or value it does not allow.
    async fn ask_http2(&self, sent: &Sent<'_>) -> Option<Answered> {
        let mut request =
            Request::builder().method(&sent.method).uri(format!("http://localhost{}", sent.path));
        for &(name, value) in &sent.lines {
            request = request.header(name.as_bytes(), value);
        }
        let request = request.body(Full::new(Bytes::copy_from_slice(sent.body))).ok()?;

        let stream = TokioIo::new(TcpStream::connect(self.address).await.unwrap());
        let connected = hyper::client::conn::http2::handshake(TokioExecutor::new(), stream).await;
        let (mut sender, connection) = connected.unwrap();
        task::spawn(connection);

        let (parts, body) = sender.send_request(request).await.unwrap().into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        Some(Answered::new(parts.status.as_u16(), &body))
    }
}
