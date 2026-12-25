use std::error::Error;
use std::io;
use std::net::SocketAddr;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use service_process::environment::ListenAddress;
use service_process::telemetry::Telemetry;
use sync_core::limits::ByteCount;
use sync_http::connections::{ConnectionLimits, Connections};
use sync_postgres::claims::ServiceClaim;
use sync_postgres::store::PgStore;
use sync_server::threads::EngineThreads;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::task::JoinSet;
use tokio::time::{MissedTickBehavior, sleep};
use tokio_util::sync::CancellationToken;

use crate::errors::{RunError, ServiceError, StartError};

// One of a service's two listeners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listener {
    Public,
    Internal,
}

impl Listener {
    // The longest head the internal listener reads: those who ask there send a bearer and a few short lines.
    pub const INTERNAL_HEAD: ByteCount = ByteCount::new(16 * 1024);

    pub fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Internal => "internal",
        }
    }

    // Both have the library's bounds, the minute an exchange has among them. The agents' gateway may have 819 calls at one internal listener, and the platform asks there too, so none is closed for want of a place: a call that is may have run, for all its agent knows.
    pub fn connections(self, engine: Arc<EngineThreads>) -> Connections {
        let limits = ConnectionLimits::new();
        let limits = match self {
            Self::Public => limits,
            Self::Internal => {
                limits.with_open(2 * Connections::OPEN).with_head(Self::INTERNAL_HEAD)
            }
        };
        Connections::new(engine).with_limits(limits)
    }

    pub async fn bind(self, address: &ListenAddress) -> Result<TcpListener, StartError> {
        TcpListener::bind(address.as_str()).await.map_err(|error| StartError::Bind {
            listener: self,
            address: address.clone(),
            error,
        })
    }

    // Serves until `serving` ends, then answers why, named: it stopped by itself, or it panicked.
    pub async fn serve(self, serving: impl Future<Output = ()>) -> RunError {
        let served = AssertUnwindSafe(serving).catch_unwind().await;

        match served {
            Ok(()) => RunError::ListenerEnded(self),
            Err(_) => RunError::ListenerPanicked(self),
        }
    }
}

// Work a product does beside its listeners, a pass at a time: `Running` repeats it, rests it, names it and stops it.
pub trait Worker: Send + Sync + 'static {
    // As a line calls it: `listing` is the listing worker.
    fn name(&self) -> &'static str;

    // How long it rests after a pass that panicked.
    fn rest(&self) -> Duration;

    // One pass, answering how long to rest before the next. It tells its own failures, in lines that hold no one's words. One of several steps begins none once `stop` is told; what it is at by then is cut by its bound.
    fn pass<'a>(&'a mut self, stop: &'a CancellationToken) -> BoxFuture<'a, Duration>;
}

// A service that is started and bound: what it holds until it stops.
pub struct Running {
    engine: Arc<EngineThreads>,
    store: PgStore,
    claim: ServiceClaim,
    workers: Vec<Box<dyn Worker>>,
    public: TcpListener,
    public_routes: Router,
    internal: TcpListener,
    internal_routes: Router,
}

impl Running {
    // How often the store's claim is asked whether it stands: a service that lost it stops.
    pub const CLAIM_CONFIRM: Duration = Duration::from_secs(5);

    pub fn new(
        engine: Arc<EngineThreads>,
        store: PgStore,
        claim: ServiceClaim,
        workers: Vec<Box<dyn Worker>>,
        public: (TcpListener, Router),
        internal: (TcpListener, Router),
    ) -> Self {
        let (public, public_routes) = public;
        let (internal, internal_routes) = internal;

        Self {
            engine,
            store,
            claim,
            workers,
            public,
            public_routes,
            internal,
            internal_routes,
        }
    }

    // Starts and serves until SIGTERM, SIGINT or `stop`, which stop the start too; logs once the failure it ends by.
    pub async fn run<S: Error>(
        start: impl Future<Output = Result<Running, S>>,
        stop: CancellationToken,
    ) -> Result<(), ServiceError<S>> {
        let mut terminate = signal(SignalKind::terminate()).map_err(ServiceError::Signals)?;
        let mut interrupt = signal(SignalKind::interrupt()).map_err(ServiceError::Signals)?;
        let signalled = stop.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
                () = signalled.cancelled() => return,
            }
            tracing::info!("the service is asked to stop");
            signalled.cancel();
        });

        let started = tokio::select! {
            started = start => started,
            () = stop.cancelled() => {
                tracing::info!("the service stops before it serves");
                return Ok(());
            }
        };
        let running = match started {
            Ok(running) => running,
            Err(error) => {
                tracing::error!(%error, "the service did not start");
                return Err(ServiceError::Start(error));
            }
        };

        running.serve(stop).await?;
        Ok(())
    }

    // A worker's whole life: a pass, its rest and the next, until `stop`, which ends a rest at once and a pass by its bound.
    pub async fn work(mut worker: Box<dyn Worker>, stop: CancellationToken) {
        let name = worker.name();
        while !stop.is_cancelled() {
            // The hook tells a panic as it happens, by this name and its place; one on another thread has no name there.
            let pass = Telemetry::named(name, async { worker.pass(&stop).await });
            let rest = tokio::select! {
                biased;
                passed = AssertUnwindSafe(pass).catch_unwind() => match passed {
                    Ok(rest) => rest,
                    Err(_) => {
                        tracing::warn!("the {name} worker goes on after a panic");
                        worker.rest()
                    }
                },
                () = async {
                    stop.cancelled().await;
                    sleep(Connections::STOP).await;
                } => {
                    tracing::warn!("the {name} worker stopped: its pass under way is cut");
                    return;
                }
            };

            stop.run_until_cancelled(sleep(rest)).await;
        }
    }

    pub fn public_address(&self) -> Result<SocketAddr, io::Error> {
        self.public.local_addr()
    }

    pub fn internal_address(&self) -> Result<SocketAddr, io::Error> {
        self.internal.local_addr()
    }

    // Serves until `stop`, a lost claim or an ended listener, then stops both listeners and gives the claim up.
    pub async fn serve(self, stop: CancellationToken) -> Result<(), RunError> {
        let Self {
            engine,
            store,
            mut claim,
            workers,
            public,
            public_routes,
            internal,
            internal_routes,
        } = self;

        let listeners_stop = CancellationToken::new();
        let mut listeners = JoinSet::new();

        for (named, listener, routes) in [
            (Listener::Public, public, public_routes),
            (Listener::Internal, internal, internal_routes),
        ] {
            let connections = named.connections(Arc::clone(&engine));
            let serving = connections.serve(listener, routes, listeners_stop.clone());
            listeners.spawn(named.serve(serving));
        }

        let mut working = JoinSet::new();
        for worker in workers {
            working.spawn(Self::work(worker, listeners_stop.clone()));
        }
        tracing::info!("the service serves");

        let mut confirm = tokio::time::interval(Self::CLAIM_CONFIRM);
        confirm.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let ended = loop {
            tokio::select! {
                () = stop.cancelled() => break Ok(()),
                _ = confirm.tick() => {
                    if let Err(fault) = claim.confirm().await {
                        break Err(RunError::ClaimLost(fault));
                    }
                }
                listener = listeners.join_next() => match listener {
                    Some(Ok(ended)) => break Err(ended),
                    Some(Err(error)) => unreachable!("a listener's task catches its panic: {error}"),
                    None => unreachable!("both listeners were spawned"),
                },
            }
        };
        if let Err(error) = &ended {
            tracing::error!(%error, "the service stops");
        }

        listeners_stop.cancel();
        while listeners.join_next().await.is_some() {}
        while working.join_next().await.is_some() {}

        if let Err(fault) = claim.release().await {
            tracing::warn!(%fault, "the store's claim was not given up: it ends with its session");
        }
        store.pool().close().await;
        tracing::info!("the service stopped");
        ended
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::num::NonZeroUsize;
    use std::sync::Mutex;

    use axum::body::to_bytes;
    use axum::extract::Request;
    use axum::routing::post;
    use serde_json::{Value, json};
    use service_process::telemetry::CapturedLines;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::mpsc;
    use tokio::time::{Instant, timeout};

    use super::*;

    // What one of the worker's passes does.
    enum Step {
        Rest(Duration),
        Panic,
        StopThenTake(CancellationToken, Duration),
    }

    // Plays its steps in turn, then rests 100 s a pass; notes when each pass began, in seconds since it was made.
    struct WateringWorker {
        steps: Mutex<VecDeque<Step>>,
        made: Instant,
        began: Arc<Mutex<Vec<u64>>>,
    }

    impl WateringWorker {
        fn new(steps: Vec<Step>) -> Self {
            Self {
                steps: Mutex::new(VecDeque::from(steps)),
                made: Instant::now(),
                began: Arc::default(),
            }
        }
    }

    impl Worker for WateringWorker {
        fn name(&self) -> &'static str {
            "watering"
        }

        fn rest(&self) -> Duration {
            Duration::from_secs(2)
        }

        fn pass<'a>(&'a mut self, _: &'a CancellationToken) -> BoxFuture<'a, Duration> {
            Box::pin(async move {
                self.began.lock().unwrap().push(self.made.elapsed().as_secs());

                let step = self.steps.lock().unwrap().pop_front();
                match step {
                    Some(Step::Rest(rest)) => rest,
                    // Told as the process's hook tells it, which no test installs, since every thread's panics go to it.
                    Some(Step::Panic) => {
                        Telemetry::tell_panic(None);
                        panic!("John Doe's words")
                    }
                    Some(Step::StopThenTake(stop, time)) => {
                        stop.cancel();
                        sleep(time).await;
                        Duration::ZERO
                    }
                    None => Duration::from_secs(100),
                }
            })
        }
    }

    // Each line as its level and message.
    fn told(captured: &CapturedLines) -> Vec<Value> {
        let lines = captured.lines();
        let lines = lines.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
        lines.map(|line| json!([line["level"], line["message"]])).collect()
    }

    #[tokio::test]
    async fn a_listener_that_stops_by_itself_or_panics_is_named() {
        let ended = [
            Listener::Public.serve(async {}).await,
            Listener::Internal.serve(async { panic!("Big panic") }).await,
        ];

        let ended = ended.map(|error| error.to_string());
        assert_eq!(
            ended,
            [
                "the public listener stopped by itself",
                "the internal listener panicked"
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_worker_rests_as_long_as_its_pass_says_or_its_own_rest_after_a_panic_told_by_its_name()
     {
        let captured = CapturedLines::new();
        let _installed = captured.install();
        let stop = CancellationToken::new();
        let worker = WateringWorker::new(vec![
            Step::Rest(Duration::ZERO),
            Step::Rest(Duration::from_secs(5)),
            Step::Panic,
        ]);
        let began = Arc::clone(&worker.began);
        let from = Instant::now();

        let working = tokio::spawn(Running::work(Box::new(worker), stop.clone()));
        sleep(Duration::from_secs(10)).await;
        stop.cancel();
        working.await.unwrap();

        assert_eq!(*began.lock().unwrap(), [0, 0, 5, 7]);
        assert_eq!(from.elapsed(), Duration::from_secs(10));
        assert_eq!(
            told(&captured),
            [
                json!(["ERROR", "the watering worker panicked"]),
                json!(["WARN", "the watering worker goes on after a panic"]),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_pass_under_way_at_the_stop_has_five_seconds_to_end_and_is_then_cut() {
        let captured = CapturedLines::new();
        let _installed = captured.install();

        let mut stopped_after = Vec::new();
        for time in [Duration::from_secs(4), Duration::from_secs(600)] {
            let stop = CancellationToken::new();
            let worker = WateringWorker::new(vec![Step::StopThenTake(stop.clone(), time)]);
            let began = Arc::clone(&worker.began);
            let from = Instant::now();

            Running::work(Box::new(worker), stop).await;

            stopped_after.push((from.elapsed().as_secs(), began.lock().unwrap().len()));
        }

        assert_eq!(stopped_after, [(4, 1), (5, 1)]);
        assert_eq!(
            told(&captured),
            [json!([
                "WARN",
                "the watering worker stopped: its pass under way is cut"
            ])]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_internal_request_whose_body_never_ends_is_given_its_minute_and_five_seconds_at_a_stop()
     {
        let _installed = CapturedLines::new().install();
        let (arrived, mut arriving) = mpsc::channel(1);
        let door = async move |body: Request| {
            arrived.send(()).await.unwrap();
            to_bytes(body.into_body(), 1_000).await.unwrap()
        };
        let doors = Router::new().route("/internal/seedlings", post(door));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let stop = CancellationToken::new();
        let connections = Listener::Internal.connections(engine);
        let serving = tokio::spawn(connections.serve(listener, doors, stop.clone()));

        let unending = "POST /internal/seedlings HTTP/1.1\r\nHost: localhost\r\nContent-Length: 10\r\n\r\n[1, ";
        let from = Instant::now();
        let mut stalled = TcpStream::connect(address).await.unwrap();
        stalled.write_all(unending.as_bytes()).await.unwrap();
        let _ended = stalled.read(&mut [0; 1]).await;
        let dropped_after = from.elapsed().as_secs();
        arriving.recv().await.unwrap();

        let mut stopped = TcpStream::connect(address).await.unwrap();
        stopped.write_all(unending.as_bytes()).await.unwrap();
        arriving.recv().await.unwrap();
        let from = Instant::now();
        stop.cancel();
        timeout(Duration::from_secs(60), serving).await.unwrap().unwrap();

        assert_eq!((dropped_after, from.elapsed().as_secs()), (60, 5));
    }
}
