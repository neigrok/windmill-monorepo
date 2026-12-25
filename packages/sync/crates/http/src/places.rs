use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

// How many connections a listener may have open at once, its live sockets among them.
pub struct ConnectionPlaces {
    free: Arc<Semaphore>,
}

impl ConnectionPlaces {
    pub fn new(open: usize) -> Self {
        Self {
            free: Arc::new(Semaphore::new(open)),
        }
    }

    // The next connection's, or none while every one is taken.
    pub fn take(&self) -> Option<ConnectionPlace> {
        let permit = Arc::clone(&self.free).try_acquire_owned().ok()?;
        Some(ConnectionPlace {
            _permit: Arc::new(permit),
        })
    }
}

// One connection's place: its live socket keeps it after a switch, and it is free once neither has any of the connection.
#[derive(Clone)]
pub struct ConnectionPlace {
    _permit: Arc<OwnedSemaphorePermit>,
}
