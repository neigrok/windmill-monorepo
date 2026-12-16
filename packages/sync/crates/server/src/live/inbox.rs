use std::sync::Arc;

use crate::live::frame::{ClientFrame, LiveFrame};
use crate::live::outbox::CloseReason;
use crate::live::socket::Socket;

// What a live socket's client sends, as its door reads it. Taking a text never waits, so a `ping` is
// answered behind no request, and the requests wait their turn in the socket. Let go of, it ends the socket.
pub struct Inbox {
    socket: Arc<Socket>,
}

impl Inbox {
    pub(crate) fn new(socket: Arc<Socket>) -> Self {
        Self { socket }
    }

    // Takes one text frame. One that is no client's frame is ignored.
    pub fn receive(&mut self, text: &[u8]) {
        match ClientFrame::new(text) {
            Ok(ClientFrame::Ping) => {
                self.socket.push(LiveFrame::Pong);
            }
            Ok(ClientFrame::Request(request)) => self.socket.push_request(request),
            Err(error) => tracing::info!(%error, "a live frame is ignored"),
        }
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        self.socket.close(CloseReason::Departed);
    }
}
