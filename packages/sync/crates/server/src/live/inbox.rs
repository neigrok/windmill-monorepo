use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;

use crate::errors::ClientFrameError;
use crate::live::frame::{ClientFrame, LiveFrame};
use crate::live::outbox::CloseReason;
use crate::live::socket::Socket;
use crate::ports::clock::Clock;

// Taking a text never waits, so a `ping` answers past requests; a non-frame is ignored, the first logged, all counted.
pub struct Inbox {
    socket: Arc<Socket>,
    clock: Arc<dyn Clock>,
    received: usize,
    ignored: usize,
}

impl Inbox {
    pub(crate) fn new(socket: Arc<Socket>, clock: Arc<dyn Clock>) -> Self {
        Self {
            socket,
            clock,
            received: 0,
            ignored: 0,
        }
    }

    // The texts and binary messages taken, and how many of them were no frame.
    pub fn received(&self) -> usize {
        self.received
    }

    pub fn ignored(&self) -> usize {
        self.ignored
    }

    // Polls the read only while the socket is open, as a ping's answer could finish a text its writer gave up.
    pub async fn while_open<R: Future>(&mut self, read: R) -> Result<R::Output, CloseReason> {
        let mut read = pin!(read);
        poll_fn(|context| {
            let polled = self.socket.poll_connection(self.clock.now(), read.as_mut(), context);
            match polled {
                Ok(Poll::Pending) => Poll::Pending,
                Ok(Poll::Ready(output)) => Poll::Ready(Ok(output)),
                Err(reason) => Poll::Ready(Err(reason)),
            }
        })
        .await
    }

    // Takes one whole text.
    pub fn receive(&mut self, text: &[u8]) {
        self.socket.hear();
        self.received += 1;

        match ClientFrame::new(text) {
            Ok(ClientFrame::Ping) => {
                self.socket.push(LiveFrame::Pong);
            }
            Ok(ClientFrame::Request(request)) => self.socket.push_request(request),
            Err(error) => self.ignore(&error),
        }
    }

    // Takes one whole binary message, which no frame is.
    pub fn receive_binary(&mut self) {
        self.socket.hear();
        self.received += 1;
        self.ignore(&ClientFrameError::NotText);
    }

    // Something of the WebSocket's own came whole: a ping, a pong or a close.
    pub fn hear(&mut self) {
        self.socket.hear();
    }

    fn ignore(&mut self, error: &ClientFrameError) {
        if self.ignored == 0 {
            tracing::info!(%error, "a live socket's first message that is no frame is ignored");
        }
        self.ignored += 1;
    }
}

// Let go of after its connection, so the place it gives back is one whose buffers are gone.
impl Drop for Inbox {
    fn drop(&mut self) {
        self.socket.close(CloseReason::Departed);
        self.socket.give_place_back();
    }
}
