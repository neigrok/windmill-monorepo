use futures_util::future::BoxFuture;
use hyper::upgrade::OnUpgrade;
use sync_server::errors::Panic;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::line::SocketLine;
use crate::live::socket::{Ending, LiveSocket};
use crate::places::ConnectionPlace;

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

// Upgraded live sockets, each in its connection's place; at the stop each finishes its text and closes, or is cut.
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

    // Runs an upgraded socket and its client's request handling beside it; a panic in either ends that socket alone.
    pub fn run(
        &self,
        place: ConnectionPlace,
        socket: LiveSocket,
        upgrade: OnUpgrade,
        // Boxed, as each layer of the task would hold it twice for as long as the socket is open.
        subscribing: BoxFuture<'static, ()>,
    ) {
        let stop = self.stop.clone();
        let cut = self.cut.clone();
        self.running.spawn(async move {
            // Let go of last, when the connection is gone, or when the switch to it never came.
            let _place = place;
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
                Err(_) => {
                    tracing::error!("a live socket ended in a panic");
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
