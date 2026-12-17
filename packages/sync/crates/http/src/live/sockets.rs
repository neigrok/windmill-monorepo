use std::future::Future;

use hyper::upgrade::OnUpgrade;
use sync_server::errors::Panic;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::line::SocketLine;
use crate::live::socket::{Ending, LiveSocket};

// How a live socket's task ends, which its line names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketEnd {
    Ran(Ending),
    // The stop's bound passed, or a panic ended it, wherever it was: nothing more is sent.
    Cut,
    Panicked,
}

impl SocketEnd {
    pub fn code(self) -> Option<CloseCode> {
        match self {
            Self::Ran(ending) => ending.code(),
            Self::Cut | Self::Panicked => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ran(ending) => ending.name(),
            Self::Cut => "cut",
            Self::Panicked => "panicked",
        }
    }
}

// Where the live sockets of a service's connections run once upgraded, apart from the connections, whose
// count they leave. At the stop each finishes the text it is writing and closes; what is left past the
// stop's bound is cut.
pub struct LiveSockets {
    running: TaskTracker,
    stop: CancellationToken,
    cut: CancellationToken,
}

impl LiveSockets {
    pub fn new() -> Self {
        Self {
            running: TaskTracker::new(),
            stop: CancellationToken::new(),
            cut: CancellationToken::new(),
        }
    }

    // Runs a socket once its connection is upgraded, and what carries out its client's requests beside it.
    // A panic in either ends that socket alone.
    pub fn run<F>(&self, socket: LiveSocket, upgrade: OnUpgrade, subscribing: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let stop = self.stop.clone();
        let cut = self.cut.clone();
        self.running.spawn(async move {
            let mut line = SocketLine::new();
            let runs = async {
                let end = tokio::select! {
                    biased;
                    () = cut.cancelled() => SocketEnd::Cut,
                    ending = socket.run(upgrade, subscribing, stop, &line) => SocketEnd::Ran(ending),
                };
                Ok::<SocketEnd, Panic>(end)
            };
            let end = match Panic::catch(runs).await {
                Ok(end) => end,
                Err(panic) => {
                    tracing::error!(%panic, "a live socket ended in a panic");
                    SocketEnd::Panicked
                }
            };
            line.end(end);
        });
    }

    // How many still run.
    pub fn running(&self) -> usize {
        self.running.len()
    }

    pub fn stop(&self) {
        self.stop.cancel();
    }

    pub fn cut(&self) {
        self.cut.cancel();
    }

    // Once every socket has ended, those that begin meanwhile with them.
    pub async fn ended(&self) {
        self.running.close();
        self.running.wait().await;
    }
}

impl Default for LiveSockets {
    fn default() -> Self {
        Self::new()
    }
}
