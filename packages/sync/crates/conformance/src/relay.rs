use std::collections::BTreeMap;
use std::future;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgSslMode};
use sqlx::{ConnectOptions, Connection, PgConnection, PgPool};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream, UnixStream};

use crate::errors::CorpusError;

// Failed with this SQLSTATE, never run as its session ends, or run and never answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Break {
    Failed(&'static str),
    Lost,
    Unanswered,
}

// A statement is a query, simple or prepared; a trip, any wait for the server, a prepare included; a row, one answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    statements: usize,
    trips: usize,
    rows: usize,
}

impl Sent {
    pub fn statements(&self) -> usize {
        self.statements
    }

    pub fn trips(&self) -> usize {
        self.trips
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    // One trip more, carrying so many statements.
    fn add_trip(&mut self, statements: usize) {
        self.trips += 1;
        self.statements += statements;
    }

    fn add_row(&mut self) {
        self.rows += 1;
    }
}

// What passed since the last take, and the statements from there on that are to break.
#[derive(Debug, Default)]
struct Passage {
    sent: Sent,
    breaks: BTreeMap<usize, Break>,
    is_silent: bool,
}

impl Passage {
    // From here on, breaking these statements.
    fn new(breaks: BTreeMap<usize, Break>) -> Self {
        Self {
            sent: Sent::default(),
            breaks,
            is_silent: false,
        }
    }

    fn sent(&self) -> Sent {
        self.sent
    }

    // One row more that the server answered.
    fn answer_row(&mut self) {
        self.sent.add_row();
    }

    fn is_silent(&self) -> bool {
        self.is_silent
    }

    // Passes nothing on from here.
    fn fall_silent(&mut self) {
        self.is_silent = true;
    }

    // One trip more, broken whole where a statement it carries is to break.
    fn pass(&mut self, trip: &Trip) -> Option<Break> {
        let first = self.sent.statements() + 1;
        self.sent.add_trip(trip.statements().count());
        let after = self.sent.statements() + 1;

        let (k, _) = self.breaks.range(first..after).next()?;
        let k = *k;
        self.breaks.remove(&k)
    }
}

// Relays a store to its PostgreSQL server, counting what it sends and breaking the statement named.
pub struct Relay {
    options: PgConnectOptions,
    passage: Arc<Mutex<Passage>>,
    farewell_hold: Arc<Mutex<Duration>>,
}

impl Relay {
    const IDLE_WITHIN: Duration = Duration::from_secs(20);

    // Listens on a local port, relaying each connection unencrypted to the server `upstream` names.
    pub async fn new(upstream: &PgConnectOptions) -> Result<Self, sqlx::Error> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();

        let mut relayed = upstream.to_url_lossy();
        let addressed = relayed.set_host(Some("127.0.0.1")).is_ok();
        if !addressed || relayed.set_port(Some(port)).is_err() {
            return Err(sqlx::Error::Configuration(
                "a server with no address".into(),
            ));
        }
        let options = PgConnectOptions::from_url(&relayed)?.ssl_mode(PgSslMode::Disable);

        let passage = Arc::new(Mutex::new(Passage::default()));
        let farewell_hold = Arc::new(Mutex::new(Duration::ZERO));
        let upstream = upstream.clone();
        let counted = Arc::clone(&passage);
        let held = Arc::clone(&farewell_hold);
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let session =
                    Session::new(upstream.clone(), Arc::clone(&counted), Arc::clone(&held));
                tokio::spawn(async move { session.relay(client).await });
            }
        });

        Ok(Self {
            options,
            passage,
            farewell_hold,
        })
    }

    // Where a store connects to be counted.
    pub fn options(&self) -> &PgConnectOptions {
        &self.options
    }

    // What was sent since the last take.
    pub fn take(&self) -> Sent {
        let mut passage = self.passage.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *passage).sent()
    }

    // As `take`, once every connection is idle: one dropped in a transaction rolls back on its way there.
    pub async fn take_once_idle(&self, pool: &PgPool) -> Result<Sent, CorpusError> {
        let all_idle = async {
            while pool.num_idle() < pool.size() as usize {
                tokio::time::sleep(Duration::from_micros(100)).await;
            }
        };
        let waited = tokio::time::timeout(Self::IDLE_WITHIN, all_idle).await;

        waited.map(|()| self.take()).map_err(|_| CorpusError::ConnectionHeld {
            open: pool.size(),
            idle: pool.num_idle(),
            waited: Self::IDLE_WITHIN,
        })
    }

    // Breaks the k-th statement from here on.
    pub fn break_at(&self, k: usize, broken: Break) {
        let mut passage = self.passage.lock().unwrap_or_else(PoisonError::into_inner);
        *passage = Passage::new(BTreeMap::from([(k, broken)]));
    }

    // Passes nothing on from here, and tells nobody: so a host that is lost leaves its clients.
    pub fn fall_silent(&self) {
        let mut passage = self.passage.lock().unwrap_or_else(PoisonError::into_inner);
        passage.fall_silent();
    }

    // Holds each client's farewell back so long from here, its Terminate or the end of its connection: the
    // server ends a session that much after its client let it go.
    pub fn hold_farewells(&self, by: Duration) {
        *self.farewell_hold.lock().unwrap_or_else(PoisonError::into_inner) = by;
    }
}

// One relayed connection, silent to its client once an answer is to be lost.
struct Session {
    upstream: PgConnectOptions,
    passage: Arc<Mutex<Passage>>,
    farewell_hold: Arc<Mutex<Duration>>,
    process: AtomicI32,
    silent: AtomicBool,
}

impl Session {
    // PostgreSQL's message types: those of the server.
    const PROCESS: u8 = b'K';
    const READY: u8 = b'Z';
    const DATA_ROW: u8 = b'D';

    fn new(
        upstream: PgConnectOptions,
        passage: Arc<Mutex<Passage>>,
        farewell_hold: Arc<Mutex<Duration>>,
    ) -> Self {
        Self {
            upstream,
            passage,
            farewell_hold,
            process: AtomicI32::new(0),
            silent: AtomicBool::new(false),
        }
    }

    // Each way goes on alone, and either's end closes both.
    async fn relay(&self, client: TcpStream) -> io::Result<()> {
        client.set_nodelay(true)?;
        let (client_reads, client_writes) = client.into_split();

        let (server_reads, server_writes): (
            Box<dyn AsyncRead + Unpin + Send>,
            Box<dyn AsyncWrite + Unpin + Send>,
        ) = match self.upstream.get_socket() {
            Some(directory) => {
                let socket = directory.join(format!(".s.PGSQL.{}", self.upstream.get_port()));
                let (reads, writes) = UnixStream::connect(socket).await?.into_split();
                (Box::new(reads), Box::new(writes))
            }
            None => {
                let address = (self.upstream.get_host(), self.upstream.get_port());
                let server = TcpStream::connect(address).await?;
                server.set_nodelay(true)?;
                let (reads, writes) = server.into_split();
                (Box::new(reads), Box::new(writes))
            }
        };

        tokio::select! {
            sent = self.send(client_reads, server_writes) => sent,
            answered = self.answer(server_reads, client_writes) => answered,
        }
    }

    // What the client sends, a round trip's messages at a time, its statement broken where it is to be.
    async fn send(
        &self,
        client: OwnedReadHalf,
        mut server: Box<dyn AsyncWrite + Unpin + Send>,
    ) -> io::Result<()> {
        let mut client = BufReader::new(client);
        let startup_length = client.read_u32().await?;
        let mut startup = vec![0; startup_length.saturating_sub(4) as usize];
        client.read_exact(&mut startup).await?;
        server.write_u32(startup_length).await?;
        server.write_all(&startup).await?;

        loop {
            let trip = match Trip::read(&mut client).await {
                Ok(trip) => trip,
                Err(ended) => {
                    self.hold_farewell().await;
                    return Err(ended);
                }
            };
            if self.passage.lock().unwrap_or_else(PoisonError::into_inner).is_silent() {
                return future::pending().await;
            }
            if !trip.is_answered() {
                if trip.is_farewell() {
                    self.hold_farewell().await;
                }
                server.write_all(&trip.bytes()).await?;
                continue;
            }

            let broken = self.passage.lock().unwrap_or_else(PoisonError::into_inner).pass(&trip);
            let sent = match broken {
                None => trip.bytes(),
                Some(Break::Failed(sqlstate)) => trip.failure(sqlstate).bytes(),
                Some(Break::Lost) => {
                    self.end_session().await.map_err(io::Error::other)?;
                    vec![]
                }
                Some(Break::Unanswered) => {
                    self.silent.store(true, Ordering::SeqCst);
                    trip.bytes()
                }
            };

            server.write_all(&sent).await?;
            server.flush().await?;
        }
    }

    // What the server answers, until it goes or has answered what nobody is to hear.
    async fn answer(
        &self,
        server: Box<dyn AsyncRead + Unpin + Send>,
        mut client: OwnedWriteHalf,
    ) -> io::Result<()> {
        let mut server = BufReader::new(server);
        let mut answered = Vec::new();
        loop {
            let message = match Message::read(&mut server).await {
                Ok(message) => message,
                Err(gone) => {
                    client.write_all(&answered).await?;
                    client.shutdown().await?;
                    return Err(gone);
                }
            };

            if message.kind == Self::PROCESS
                && let Some(process) = message.body.first_chunk()
            {
                self.process.store(i32::from_be_bytes(*process), Ordering::SeqCst);
            }
            if message.kind == Self::DATA_ROW {
                self.passage.lock().unwrap_or_else(PoisonError::into_inner).answer_row();
            }
            if self.silent.load(Ordering::SeqCst) {
                if message.kind == Self::READY {
                    return Ok(());
                }
                continue;
            }

            message.write(&mut answered);
            if server.buffer().is_empty() {
                client.write_all(&answered).await?;
                answered.clear();
            }
        }
    }

    // Waits as long as the relay holds a farewell back.
    async fn hold_farewell(&self) {
        let held = *self.farewell_hold.lock().unwrap_or_else(PoisonError::into_inner);
        tokio::time::sleep(held).await;
    }

    // Ends the session at the server, as an operator or a failover does.
    async fn end_session(&self) -> Result<(), sqlx::Error> {
        let mut operator = PgConnection::connect_with(&self.upstream).await?;
        sqlx::query("select pg_terminate_backend($1)")
            .bind(self.process.load(Ordering::SeqCst))
            .execute(&mut operator)
            .await?;
        operator.close().await
    }
}

// What a client sends until it waits for the server, or a password or a farewell, sent by itself.
struct Trip {
    messages: Vec<Message>,
}

impl Trip {
    // PostgreSQL's message types: those of the client, with those that end a trip.
    const QUERY: u8 = b'Q';
    const EXECUTE: u8 = b'E';
    const SYNC: u8 = b'S';
    const TERMINATE: u8 = b'X';
    const BY_THEMSELVES: [u8; 2] = [b'p', Self::TERMINATE];

    async fn read(client: &mut (dyn AsyncRead + Unpin + Send)) -> io::Result<Self> {
        let mut trip = Self { messages: vec![] };
        loop {
            let message = Message::read(client).await?;
            let alone = Self::BY_THEMSELVES.contains(&message.kind);
            trip.messages.push(message);

            if alone || trip.is_answered() {
                return Ok(trip);
            }
        }
    }

    // Whether the client waits for what it sent to be answered.
    fn is_answered(&self) -> bool {
        let last = self.messages.last();
        last.is_some_and(|last| last.kind == Self::QUERY || last.kind == Self::SYNC)
    }

    // Whether the client says goodbye: the server ends the session once it reads that.
    fn is_farewell(&self) -> bool {
        self.messages.last().is_some_and(|last| last.kind == Self::TERMINATE)
    }

    fn statements(&self) -> impl Iterator<Item = &Message> {
        let messages = self.messages.iter();
        messages.filter(|message| message.kind == Self::QUERY || message.kind == Self::EXECUTE)
    }

    // A query that fails in its place, undoing first a transaction that its one statement would end.
    fn failure(&self, sqlstate: &str) -> Message {
        let ends_transaction = self.statements().any(|statement| {
            [&b"COMMIT"[..], &b"ROLLBACK"[..]].iter().any(|end| {
                let start = statement.body.get(..end.len());
                start.is_some_and(|start| start.eq_ignore_ascii_case(end))
            })
        });
        let undone = if ends_transaction { "rollback; " } else { "" };
        let failure = format!(
            "{undone}do $$ begin raise exception 'a statement broken on its way' \
             using errcode = '{sqlstate}'; end $$\0"
        );

        Message {
            kind: Self::QUERY,
            body: failure.into_bytes(),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for message in &self.messages {
            message.write(&mut bytes);
        }
        bytes
    }
}

// One message of PostgreSQL's protocol past the startup: its type and its body.
struct Message {
    kind: u8,
    body: Vec<u8>,
}

impl Message {
    async fn read(reads: &mut (dyn AsyncRead + Unpin + Send)) -> io::Result<Self> {
        let kind = reads.read_u8().await?;
        let length = reads.read_u32().await?;
        let mut body = vec![0; length.saturating_sub(4) as usize];
        reads.read_exact(&mut body).await?;
        Ok(Self { kind, body })
    }

    fn write(&self, out: &mut Vec<u8>) {
        let length = u32::try_from(self.body.len() + 4).unwrap_or(u32::MAX);
        out.push(self.kind);
        out.extend(length.to_be_bytes());
        out.extend(&self.body);
    }

    fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        self.write(&mut bytes);
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn each_statement_of_a_trip_counts_and_any_one_of_them_breaks_the_trip() {
        let sent = [
            Message {
                kind: b'P',
                body: b"\0insert into t values (1)\0\0\0".to_vec(),
            },
            Message {
                kind: b'B',
                body: vec![0; 8],
            },
            Message {
                kind: b'E',
                body: vec![0; 5],
            },
            Message {
                kind: b'E',
                body: vec![0; 5],
            },
            Message {
                kind: b'S',
                body: vec![],
            },
            Message {
                kind: b'P',
                body: b"\0select 1\0\0\0".to_vec(),
            },
            Message {
                kind: b'S',
                body: vec![],
            },
            Message {
                kind: b'Q',
                body: b"commit\0".to_vec(),
            },
        ];
        let sent: Vec<u8> = sent.iter().flat_map(Message::bytes).collect();
        let mut client = &sent[..];
        let mut passage = Passage::new(BTreeMap::from([(2, Break::Lost)]));

        let mut passed = Vec::new();
        while !client.is_empty() {
            let trip = Trip::read(&mut client).await.unwrap();
            let broken = passage.pass(&trip);
            passed.push((broken, passage.sent().statements(), passage.sent().trips()));
        }

        assert_eq!(
            passed,
            [(Some(Break::Lost), 2, 1), (None, 2, 2), (None, 3, 3)]
        );
    }
}
