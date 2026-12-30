#![cfg(test)]

mod bodies;
mod live;
mod outcomes;
mod recorded;
mod shares;
mod stops;

use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderName, HeaderValue};
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_http::actions::Actions;
use sync_http::connections::{ConnectionLimits, Connections};
use sync_http::doors::Doors;
use sync_http::head::AddressSource;
use sync_http::live::handshake::Origins;
use sync_http::routes::router;
use sync_memory::clock::MemoryClock;
use sync_memory::state::ServerState;
use sync_memory::store::MemoryStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::memory::MemoryProbeTables;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::client::ClientAddress;
use sync_server::envelope::{Answer, Envelope, ErrorCode, Received, SentCredentials};
use sync_server::errors::{
    ActionFault, AdapterReport, CredentialsFault, StoreFault, TransientCause,
};
use sync_server::live::hub::{LiveHub, LiveLimits};
use sync_server::live::subscriber::Subscriber;
use sync_server::ports::principal::{
    Credentials, Principal, Session, SessionId, SessionToken, Sessions,
};
use sync_server::ports::product::NothingElsewhere;
use sync_server::ports::store::Epoch;
use sync_server::threads::EngineThreads;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::{self, JoinHandle};
use tokio::time::{self, sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;
use tracing::subscriber::{self, DefaultGuard};

use crate::recorded::{Log, RecordedLines};

// Actions doing what each request tells them by its token, body or header; `wait`, Held Doe and Late Doe hold until let go.
struct ToldActions {
    began: UnboundedSender<String>,
    let_go: Arc<Semaphore>,
    hub: Arc<LiveHub>,
    store: MemoryStore<MemoryProbeTables>,
}

impl ToldActions {
    fn counted(name: &str, count: usize) -> Canonical {
        let mut body = ObjectWriter::new();
        body.count(name, count as u64);
        body.finish()
    }

    // `{"page":[111]}`, of any length at once: nothing of it is escaped.
    fn page(length: usize) -> Canonical {
        let mut body = ObjectWriter::new();
        body.stored_items("page", &"1".repeat(length));
        body.finish()
    }

    async fn wait(&self, received: &Received<'_>) {
        let token = str::from_utf8(received.headers()[0].1).unwrap();
        let body = str::from_utf8(received.body()).unwrap();
        self.began.send(format!("{token}: {body}")).unwrap();
        self.let_go.acquire().await.unwrap().forget();
    }
}

impl Actions for ToldActions {
    fn server_now(&self) -> EpochMs {
        EpochMs::new(1_000).unwrap()
    }

    async fn envelope(&self, received: &Received<'_>) -> Result<Envelope, CredentialsFault> {
        let token = match SentCredentials::new(received.headers()) {
            SentCredentials::None => return Ok(Envelope::Served(Principal::Anonymous)),
            SentCredentials::Bearer(token) => token,
            SentCredentials::Unresolvable
            | SentCredentials::Cookie(_)
            | SentCredentials::Both { .. } => {
                return Ok(Envelope::Refused(ErrorCode::Unauthenticated));
            }
        };
        let report = || AdapterReport::new("sessions", "John Doe's token went unread");
        match &*token {
            "nobody" => return Ok(Envelope::Refused(ErrorCode::Unauthenticated)),
            "outage" => return Err(CredentialsFault::Transient(report())),
            "misread" => return Err(CredentialsFault::Fault(report())),
            _ => {}
        }

        let account = AccountId::new(&token.replace('-', " ")).unwrap();
        let session = Session::new(
            SessionId::new(&token),
            account,
            EpochMs::new(2_000).unwrap(),
        );
        Ok(Envelope::Served(Principal::Account(Sessions::new(session))))
    }

    async fn hello(&self, received: &Received<'_>) -> Result<Answer, ActionFault> {
        let length = received.headers().iter().find(|(name, _)| *name == "x-length");
        let answer = match length {
            Some((_, length)) => Self::page(str::from_utf8(length).unwrap().parse().unwrap()),
            None => Self::counted("hello", 1),
        };
        Ok(Answer::ok(answer))
    }

    async fn push(&self, received: &Received<'_>) -> Result<Answer, ActionFault> {
        if received.body().starts_with(b"wait") {
            self.wait(received).await;
        }

        match received.body() {
            b"panic" | b"wait, panic" => panic!("John Doe's secret plan"),
            b"fault" => {
                let report = AdapterReport::new("memory", "John Doe's row is locked");
                let cause = TransientCause::LockTimeout(report);
                Err(ActionFault::Store(StoreFault::Transient(cause)))
            }
            b"wait" => Ok(Answer::ok(Self::counted("waited", 1))),
            b"wait, long" => Ok(Answer::ok(Self::page(50_000_000))),
            body => Ok(Answer::ok(Self::counted("received", body.len()))),
        }
    }

    async fn pull(&self, received: &Received<'_>) -> Result<Answer, ActionFault> {
        let body = str::from_utf8(received.body()).unwrap();
        let length = match body.strip_prefix("wait, ") {
            Some(length) => {
                self.wait(received).await;
                length
            }
            None => body,
        };
        Ok(Answer::ok(Self::page(length.parse().unwrap())))
    }

    async fn open_live(
        &self,
        received: &Received<'_>,
        address: ClientAddress,
    ) -> Result<Upgrade, ActionFault> {
        if received.headers().iter().any(|(_, value)| *value == b"Bearer Late-Doe") {
            self.wait(received).await;
        }

        let open_live = OpenLive::new(&self.store, &ToldSessions, &self.hub);
        open_live.run(received, address, self.server_now()).await
    }

    async fn carry_out(&self, subscriber: Subscriber) {
        if subscriber.principal().account().map(AccountId::as_str) == Some("Panic Doe") {
            panic!("Panic Doe's secret plan");
        }

        let held = subscriber.principal().account().map(AccountId::as_str) == Some("Held Doe");
        if held {
            self.began.send("Held Doe's socket".to_string()).unwrap();
            self.let_go.acquire().await.unwrap().forget();
        }
        subscriber.run(&self.store, &NothingElsewhere).await;
    }
}

// A token names its account, but `outage-at-open` (transient) and `misread-at-open` fail as a socket opens.
struct ToldSessions;

impl Credentials for ToldSessions {
    async fn resolve(&self, token: &SessionToken) -> Result<Option<Session>, CredentialsFault> {
        let report = || AdapterReport::new("sessions", "John Doe's token went unread");
        match token.as_str() {
            "nobody" => return Ok(None),
            "outage" | "outage-at-open" => return Err(CredentialsFault::Transient(report())),
            "misread" | "misread-at-open" => return Err(CredentialsFault::Fault(report())),
            _ => {}
        }

        let account = AccountId::new(&token.as_str().replace('-', " ")).unwrap();
        let session = Session::new(
            SessionId::new(token.as_str()),
            account,
            EpochMs::new(2_000).unwrap(),
        );
        Ok(Some(session))
    }
}

// The doors over those actions, on one real port, the hub their live sockets are on, and every line they log.
struct Server {
    address: SocketAddr,
    began: UnboundedReceiver<String>,
    let_go: Arc<Semaphore>,
    hub: Arc<LiveHub>,
    stop: CancellationToken,
    served: JoinHandle<()>,
    log: Arc<Log>,
    _recorded: DefaultGuard,
}

impl Server {
    // On one engine thread.
    async fn start(limits: ConnectionLimits) -> Self {
        Self::start_on(1, limits).await
    }

    async fn start_on(workers: usize, limits: ConnectionLimits) -> Self {
        Self::start_live(workers, limits, LiveLimits::new()).await
    }

    async fn start_live(workers: usize, limits: ConnectionLimits, live: LiveLimits) -> Self {
        Self::start_holding(workers, limits, live, ByteCount::new(100_000_000)).await
    }

    async fn start_holding(
        workers: usize,
        limits: ConnectionLimits,
        live: LiveLimits,
        held: ByteCount,
    ) -> Self {
        let log = Arc::new(Log::default());
        let recorded = subscriber::set_default(RecordedLines::new(Arc::clone(&log)));
        let (told, began) = mpsc::unbounded_channel();
        let let_go = Arc::new(Semaphore::new(0));
        let hub = LiveHub::new(Arc::new(MemoryClock::new(EpochMs::new(1_000).unwrap())));
        let hub = Arc::new(hub.with_limits(live));
        let actions = ToldActions {
            began: told,
            let_go: Arc::clone(&let_go),
            hub: Arc::clone(&hub),
            store: Self::store(),
        };

        let engine = Arc::new(EngineThreads::new(NonZeroUsize::new(workers).unwrap()).unwrap());
        let doors = Doors::new(
            actions,
            Arc::clone(&engine),
            held,
            AddressSource::Edge(HeaderName::from_static("cf-connecting-ip")),
            Origins::new(&[HeaderValue::from_static("https://windmill.works")]),
            Epoch::new("Epoch one").unwrap(),
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let stop = CancellationToken::new();
        let connections = Connections::new(engine).with_limits(limits);
        let served = task::spawn(connections.serve(listener, router(doors), stop.clone()));
        Self {
            address,
            began,
            let_go,
            hub,
            stop,
            served,
            log,
            _recorded: recorded,
        }
    }

    // The probe's store, holding John Doe and Jane Doe.
    fn store() -> MemoryStore<MemoryProbeTables> {
        let state = br#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0},
            "accounts": {"John Doe": {"name": "John Doe"}, "Jane Doe": {"name": "Jane Doe"}}}"#;
        let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
        let state = ServerState::seeded(&Json::parse(state).unwrap(), registry).unwrap();
        state.into_store()
    }

    // The lines logged once there are so many, or those there are after ten seconds.
    async fn logged(&self, count: usize) -> Vec<String> {
        let enough = async {
            while self.log.lines().len() < count {
                sleep(Duration::from_millis(10)).await;
            }
        };
        let _in_time = timeout(Duration::from_secs(10), enough).await;
        self.log.lines()
    }

    // A live socket upgraded from the edge's address with these extra lines, its connection reading 4 KiB at a time.
    async fn open_live(&self, address: &str, lines: &[(&str, &str)]) -> WebSocketStream<TcpStream> {
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(4_096).unwrap();
        let stream = socket.connect(self.address).await.unwrap();
        let url = format!("ws://{}/v1/sync/live?schema=6", self.address);
        let mut request = url.into_client_request().unwrap();
        let headers = request.headers_mut();
        headers.insert("cf-connecting-ip", HeaderValue::from_str(address).unwrap());
        for &(name, value) in lines {
            let name = HeaderName::from_bytes(name.as_bytes()).unwrap();
            headers.append(name, HeaderValue::from_str(value).unwrap());
        }

        let (socket, _switched) = tokio_tungstenite::client_async(request, stream).await.unwrap();
        socket
    }

    // The live sockets open and the runtime's tasks alive.
    fn running(&self) -> (usize, usize) {
        let alive = Handle::current().metrics().num_alive_tasks();
        (self.hub.metrics().sockets(), alive)
    }

    // What runs once it is no more than at the start, or after ten seconds.
    async fn settled(&self, at_start: (usize, usize)) -> (usize, usize) {
        let settles = async {
            loop {
                let (sockets, tasks) = self.running();
                if sockets <= at_start.0 && tasks <= at_start.1 {
                    return;
                }
                sleep(Duration::from_millis(10)).await;
            }
        };
        let _in_time = timeout(Duration::from_secs(10), settles).await;
        self.running()
    }

    // How many more connections are taken in before one is closed at once, each of them gone again after it.
    async fn free_places(&self) -> usize {
        let at_start = self.running();
        let request = hello("").replace("Connection: close\r\n", "");

        let mut open = Vec::new();
        loop {
            let mut client = self.connect().await;
            client.send(&request).await;
            if client.stream.read_u8().await.is_err() {
                break;
            }
            open.push(client);
        }
        let free = open.len();

        drop(open);
        self.settled(at_start).await;
        free
    }

    async fn connect(&self) -> Client {
        Client {
            stream: TcpStream::connect(self.address).await.unwrap(),
        }
    }

    // A whole request on a connection of its own, and all that comes back on it.
    async fn ask(&self, request: &str) -> String {
        let mut client = self.connect().await;
        client.send(request).await;
        client.read_answer().await
    }
}

// One connection, what is written on it and what comes back, as the bytes are.
struct Client {
    stream: TcpStream,
}

impl Client {
    async fn send(&mut self, text: &str) {
        self.stream.write_all(text.as_bytes()).await.unwrap();
    }

    // The status of the one answer that comes, and how much came of its body.
    async fn read_length(&mut self) -> (u16, usize) {
        let mut bytes = Vec::new();
        let _reset = self.stream.read_to_end(&mut bytes).await;
        let end = bytes.windows(4).position(|window| window == b"\r\n\r\n").unwrap();
        let status = str::from_utf8(&bytes[9..12]).unwrap().parse().unwrap();
        (status, bytes.len() - end - 4)
    }

    // The status of the one answer that comes, and the methods its `Allow` names.
    async fn read_allowed(&mut self) -> String {
        let mut bytes = Vec::new();
        let _reset = self.stream.read_to_end(&mut bytes).await;
        let text = String::from_utf8(bytes).unwrap();

        let (head, _body) = text.split_once("\r\n\r\n").unwrap();
        let allow = head.lines().find_map(|line| line.strip_prefix("allow: ")).unwrap_or("");
        format!("{} {allow}", &head[9..12])
    }

    // `status body` of each answer until the server closes the connection.
    async fn read_answer(&mut self) -> String {
        let mut bytes = Vec::new();
        let _reset = self.stream.read_to_end(&mut bytes).await;
        let text = String::from_utf8(bytes).unwrap();

        let answers = text.split("HTTP/1.1 ").skip(1).map(|answer| {
            let (head, body) = answer.split_once("\r\n\r\n").unwrap();
            format!("{} {body}", &head[..3])
        });
        answers.collect::<Vec<String>>().join("\n")
    }
}

// Lets this much time pass at once, jumping from timer to timer, so a test calls it with no packet in flight to wait for.
async fn elapse(duration: Duration) {
    time::pause();
    sleep(duration).await;
    time::resume();
}

fn hello(lines: &str) -> String {
    format!(
        "GET /v1/sync/hello HTTP/1.1\r\n{lines}Sync-Schema: 6\r\nHost: localhost\r\n\
         CF-Connecting-IP: 192.0.2.10\r\nConnection: close\r\n\r\n"
    )
}

fn post(endpoint: &str, token: &str, length: usize, body: &str) -> String {
    format!(
        "POST /v1/sync/{endpoint} HTTP/1.1\r\nAuthorization: Bearer {token}\r\nSync-Schema: 6\r\n\
         Host: localhost\r\nCF-Connecting-IP: 192.0.2.10\r\nConnection: close\r\n\
         Content-Length: {length}\r\n\r\n{body}"
    )
}

// An upgrade to a live socket from 192.0.2.10, which asks for its connection to close if it is refused.
fn upgrade(lines: &str) -> String {
    format!(
        "GET /v1/sync/live?schema=6 HTTP/1.1\r\n{lines}Host: localhost\r\nCF-Connecting-IP: 192.0.2.10\r\n\
         Connection: Upgrade, close\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    )
}

fn push(token: &str, body: &str) -> String {
    post("push", token, body.len(), body)
}

fn pull(token: &str, body: &str) -> String {
    post("pull", token, body.len(), body)
}
