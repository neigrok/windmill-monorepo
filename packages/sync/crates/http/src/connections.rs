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
use sync_server::threads::EngineThreads;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio::time;
use tokio_util::sync::CancellationToken;

use crate::deadline::Deadline;
use crate::head::Peer;
use crate::live::sockets::LiveSockets;
use crate::places::{ConnectionPlace, ConnectionPlaces};
use crate::written::AnswerBody;

// The bounds on connections, each its constant unless a listener, or a test, has another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectionLimits {
    open: usize,
    head: ByteCount,
    idle: Duration,
    exchange: Duration,
    stop: Duration,
}

impl ConnectionLimits {
    pub fn new() -> Self {
        Self {
            open: Connections::OPEN,
            head: Connections::HEAD_BYTES,
            idle: Connections::IDLE,
            exchange: REQUEST_TIMEOUT,
            stop: Connections::STOP,
        }
    }

    pub fn with_open(self, open: usize) -> Self {
        Self { open, ..self }
    }

    pub fn with_head(self, head: ByteCount) -> Self {
        Self { head, ..self }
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

// A public listener's HTTP/1.1 connections, serving every route; an upgraded live socket stays in its connection's place.
pub struct Connections {
    engine: Arc<EngineThreads>,
    limits: ConnectionLimits,
}

impl Connections {
    // As many as a service's sum of memory carries: thirty-two clients with every exchange they may have.
    pub const OPEN: usize = 512;

    // Past the edge's two-minute idle keep-alive, so the edge closes first and no request meets a closing connection.
    pub const IDLE: Duration = Duration::from_secs(150);

    // How much is read without the end of a request's head, and of a body or an answer at once.
    pub const HEAD_BYTES: ByteCount = ByteCount::new(65_536);

    // A head's lines, each of which takes over a hundred bytes once it is parsed, however short it is.
    pub const HEAD_LINES: usize = 100;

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

    // Serves until `stop`; then work under way has a few seconds, live sockets finish their text, and the rest is cut.
    pub async fn serve(self, listener: TcpListener, router: Router, stop: CancellationToken) {
        let places = ConnectionPlaces::new(self.limits.open);
        let mut open: JoinSet<()> = JoinSet::new();
        let sockets = Arc::new(LiveSockets::new());
        loop {
            // In this order, so that what has ended is let go of before the next one is taken in.
            let accepted = tokio::select! {
                biased;
                () = stop.cancelled() => break,
                Some(ended) = open.join_next() => {
                    // Its message may hold a person's words, and the process's own panic hook tells its place.
                    if let Err(error) = ended && error.is_panic() {
                        tracing::error!("a connection ended in a panic, with no answer");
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

            // Closed at once, so the edge answers its client now rather than after a wait or a read of the request.
            let Some(place) = places.take() else {
                tracing::warn!(
                    open = self.limits.open,
                    sockets = sockets.running(),
                    "a connection is closed: as many are open as may be"
                );
                continue;
            };
            let deadline = Arc::new(Deadline::new(self.limits.idle, self.limits.exchange));
            let connection = Connection {
                router: TowerToHyperService::new(router.clone()),
                peer: Peer::new(address.ip()),
                sockets: Arc::clone(&sockets),
                place,
                deadline,
                head: self.limits.head,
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

// One connection in its place, the router every request of it goes to, and where its socket runs once it is upgraded.
struct Connection {
    router: TowerToHyperService<Router>,
    peer: Peer,
    sockets: Arc<LiveSockets>,
    place: ConnectionPlace,
    deadline: Arc<Deadline>,
    head: ByteCount,
}

impl Connection {
    async fn serve(self, stream: TcpStream, stop: CancellationToken) {
        if let Err(error) = stream.set_nodelay(true) {
            tracing::debug!(%error, "a connection sends its last packet late");
        }
        let deadline = Arc::clone(&self.deadline);
        let mut connection = pin!(
            Builder::new()
                .max_buf_size(self.head.get())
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
        request.extensions_mut().insert(self.place.clone());
        let answered = self.router.call(request);

        Box::pin(async move {
            let mut response = answered.await?;
            let written = response.extensions_mut().remove().unwrap_or_default();
            let share = response.extensions_mut().remove();
            Ok(response.map(|body| AnswerBody::new(body, written, share, under_way)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_are_bounded_as_the_design_says_unless_a_listener_has_other_bounds() {
        let designed = ConnectionLimits::default()
            .with_open(512)
            .with_head(ByteCount::new(65_536))
            .with_idle(Duration::from_secs(150))
            .with_exchange(Duration::from_secs(60))
            .with_stop(Duration::from_secs(5));

        assert_eq!(ConnectionLimits::new(), designed);
    }
}
