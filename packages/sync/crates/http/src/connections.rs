use std::convert::Infallible;
use std::io::ErrorKind::{ConnectionAborted, ConnectionRefused, ConnectionReset};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::{Request, Response};
use hyper::body::Incoming;
use hyper::server::conn::http1::Builder;
use hyper::service::Service;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use sync_core::limits::{ByteCount, REQUEST_TIMEOUT};
use sync_server::errors::Panic;
use sync_server::threads::EngineThreads;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio::time;
use tokio_util::sync::CancellationToken;

use crate::deadline::Deadline;
use crate::head::Peer;
use crate::live::sockets::LiveSockets;
use crate::written::AnswerBody;

// The bounds on connections, each its constant unless a test shrinks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectionLimits {
    open: usize,
    idle: Duration,
    exchange: Duration,
    stop: Duration,
}

impl ConnectionLimits {
    pub fn new() -> Self {
        Self {
            open: Connections::OPEN,
            idle: Connections::IDLE,
            exchange: REQUEST_TIMEOUT,
            stop: Connections::STOP,
        }
    }

    pub fn with_open(self, open: usize) -> Self {
        Self { open, ..self }
    }

    pub fn with_idle(self, idle: Duration) -> Self {
        Self { idle, ..self }
    }

    pub fn with_exchange(self, exchange: Duration) -> Self {
        Self { exchange, ..self }
    }

    pub fn with_stop(self, stop: Duration) -> Self {
        Self { stop, ..self }
    }
}

impl Default for ConnectionLimits {
    fn default() -> Self {
        Self::new()
    }
}

// The connections of a service's public listener, HTTP/1.1 alone, as its edge speaks it: every route the
// service serves there, the sync doors among them, is answered through here, and a live socket runs here
// once its connection is upgraded. An upgraded connection counts among the open ones no more.
pub struct Connections {
    engine: Arc<EngineThreads>,
    limits: ConnectionLimits,
}

impl Connections {
    // Sixty-four clients with every exchange they may have.
    pub const OPEN: usize = 1_024;

    // Past the two minutes an edge keeps an idle connection, so the edge closes it first and no request
    // meets one that is closing.
    pub const IDLE: Duration = Duration::from_secs(150);

    // How much is read without the end of a request's head, and of a body or an answer at once.
    pub const HEAD_BYTES: ByteCount = ByteCount::new(65_536);
    pub const HEAD_LINES: usize = 1_024;

    pub const STOP: Duration = Duration::from_secs(5);

    const ACCEPT_AGAIN: Duration = Duration::from_millis(100);

    pub fn new(engine: Arc<EngineThreads>) -> Self {
        Self {
            engine,
            limits: ConnectionLimits::new(),
        }
    }

    pub fn with_limits(self, limits: ConnectionLimits) -> Self {
        Self { limits, ..self }
    }

    // Serves until `stop`. Then nothing new is accepted or begun, what is under way has a few seconds to be
    // answered, each live socket to finish the text it writes and close, and what is left is cut: its client
    // sends it again.
    pub async fn serve(self, listener: TcpListener, router: Router, stop: CancellationToken) {
        let mut open: JoinSet<()> = JoinSet::new();
        let sockets = Arc::new(LiveSockets::new());
        loop {
            // In this order, so a connection that has ended is never counted among the open ones.
            let accepted = tokio::select! {
                biased;
                () = stop.cancelled() => break,
                Some(ended) = open.join_next() => {
                    if let Err(error) = ended && error.is_panic() {
                        let panic = Panic::new(&*error.into_panic());
                        tracing::error!(%panic, "a connection ended with no answer");
                    }
                    continue;
                }
                accepted = listener.accept() => accepted,
            };
            let (stream, address) = match accepted {
                Ok(accepted) => accepted,
                // One connection failed, not the listener.
                Err(error)
                    if matches!(
                        error.kind(),
                        ConnectionRefused | ConnectionAborted | ConnectionReset
                    ) =>
                {
                    continue;
                }
                Err(error) => {
                    tracing::error!(%error, "no connection is accepted");
                    time::sleep(Self::ACCEPT_AGAIN).await;
                    continue;
                }
            };

            // Closed at once, so the edge answers its client at once. Left unaccepted, the client would wait
            // out its request; answered, the request would have to be read first, from a place of its own.
            if open.len() >= self.limits.open {
                tracing::warn!(
                    open = open.len(),
                    "a connection is closed: as many are open as may be"
                );
                continue;
            }
            let deadline = Arc::new(Deadline::new(self.limits.idle, self.limits.exchange));
            let connection = Connection {
                router: TowerToHyperService::new(router.clone()),
                peer: Peer::new(address.ip()),
                sockets: Arc::clone(&sockets),
                deadline,
            };
            open.spawn(connection.serve(stream, stop.clone()));
        }
        drop(listener);
        drop(router);

        let unclaimed = self.engine.unclaimed();
        self.engine.close();
        sockets.stop();
        let ended = async {
            while open.join_next().await.is_some() {}
            sockets.ended().await;
            self.engine.finished().await;
        };
        let cut = time::timeout(self.limits.stop, ended).await.is_err();

        let connections = open.len();
        let live = sockets.running();
        let running = self.engine.running();
        open.shutdown().await;
        sockets.cut();
        sockets.ended().await;
        if cut {
            tracing::warn!(
                connections,
                sockets = live,
                running,
                "the doors stopped: what was under way is cut"
            );
            return;
        }
        // What a client began and left, of which only the engine knows.
        let unanswered = self.engine.unclaimed() - unclaimed;
        tracing::info!(
            unanswered,
            "the doors stopped: what was under way has ended"
        );
    }
}

// One connection, the router every request of it goes to, and where its socket runs once it is upgraded.
struct Connection {
    router: TowerToHyperService<Router>,
    peer: Peer,
    sockets: Arc<LiveSockets>,
    deadline: Arc<Deadline>,
}

impl Connection {
    async fn serve(self, stream: TcpStream, stop: CancellationToken) {
        if let Err(error) = stream.set_nodelay(true) {
            tracing::debug!(%error, "a connection sends its last packet late");
        }
        let deadline = Arc::clone(&self.deadline);
        let mut connection = pin!(
            Builder::new()
                .max_buf_size(Connections::HEAD_BYTES.get())
                .max_headers(Connections::HEAD_LINES)
                .header_read_timeout(None)
                .serve_connection(TokioIo::new(stream), self)
                .with_upgrades()
        );

        let mut stopping = false;
        loop {
            tokio::select! {
                ended = connection.as_mut() => {
                    if let Err(error) = ended {
                        tracing::debug!(%error, "a connection failed");
                    }
                    return;
                }
                () = deadline.passed() => return,
                () = stop.cancelled(), if !stopping => {
                    stopping = true;
                    connection.as_mut().graceful_shutdown();
                }
            }
        }
    }
}

impl Service<Request<Incoming>> for Connection {
    type Response = Response<AnswerBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Infallible>> + Send>>;

    fn call(&self, mut request: Request<Incoming>) -> Self::Future {
        let under_way = self.deadline.begin();
        request.extensions_mut().insert(self.peer);
        request.extensions_mut().insert(Arc::clone(&self.sockets));
        let answered = self.router.call(request);

        Box::pin(async move {
            let mut response = answered.await?;
            let written = response.extensions_mut().remove().unwrap_or_default();
            Ok(response.map(|body| AnswerBody::new(body, written, under_way)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_are_bounded_as_the_design_says_unless_a_test_shrinks_them() {
        let designed = ConnectionLimits::default()
            .with_open(1_024)
            .with_idle(Duration::from_secs(150))
            .with_exchange(Duration::from_secs(60))
            .with_stop(Duration::from_secs(5));

        assert_eq!(ConnectionLimits::new(), designed);
    }
}
