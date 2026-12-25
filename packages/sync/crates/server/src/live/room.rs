use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::live::frame::LiveFrame;

// The bytes that wait in all live sockets together. It refuses none: the roster empties it once they pass its bound.
#[derive(Default)]
pub struct LiveRoom {
    held: AtomicUsize,
}

impl LiveRoom {
    pub fn held(&self) -> usize {
        self.held.load(Ordering::Relaxed)
    }
}

// What one holder has of the room, given back as it is dropped.
pub struct RoomShare {
    room: Arc<LiveRoom>,
    bytes: usize,
}

impl RoomShare {
    pub fn new(room: Arc<LiveRoom>) -> Self {
        Self { room, bytes: 0 }
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    // Holds `bytes` in place of what it held.
    pub fn hold(&mut self, bytes: usize) {
        if bytes >= self.bytes {
            self.room.held.fetch_add(bytes - self.bytes, Ordering::Relaxed);
        } else {
            self.room.held.fetch_sub(self.bytes - bytes, Ordering::Relaxed);
        }
        self.bytes = bytes;
    }
}

impl Drop for RoomShare {
    fn drop(&mut self) {
        self.hold(0);
    }
}

// A frame in every queue it waits in, with one share for them all, given back as the last of them lets go of it.
pub struct HeldFrame {
    frame: LiveFrame,
    share: RoomShare,
}

impl HeldFrame {
    pub fn new(frame: LiveFrame, room: Arc<LiveRoom>) -> Self {
        let mut share = RoomShare::new(room);
        share.hold(frame.size());
        Self { frame, share }
    }

    pub fn frame(&self) -> &LiveFrame {
        &self.frame
    }

    pub fn size(&self) -> usize {
        self.share.bytes()
    }
}
