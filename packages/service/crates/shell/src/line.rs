use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;

// A line in front of work that takes much of the memory: so many at once, and the next begin in the order they asked.
pub struct Line {
    at_once: usize,
    places: Arc<Semaphore>,
}

impl Line {
    // How long one waits for a place, which costs its client less than reading a refusal and asking again.
    pub const PATIENCE: Duration = Duration::from_secs(10);

    pub fn new(at_once: usize) -> Line {
        Line {
            at_once,
            places: Arc::new(Semaphore::new(at_once)),
        }
    }

    // The next free place, before anything is begun; one who stops waiting for it gives the turn up.
    pub async fn take_place(&self) -> Result<Place, NoPlace> {
        let turn = timeout(Self::PATIENCE, Arc::clone(&self.places).acquire_owned()).await;
        let Ok(Ok(permit)) = turn else {
            return Err(NoPlace {
                at_once: self.at_once,
            });
        };

        Ok(Place { _permit: permit })
    }
}

// A place in a line, held for as long as it lives, so the work keeps it to its end.
pub struct Place {
    _permit: OwnedSemaphorePermit,
}

// Every place stayed taken for all the time one waited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoPlace {
    at_once: usize,
}

impl fmt::Display for NoPlace {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "no place came free within {} s in a line that lets {} through at once",
            Line::PATIENCE.as_secs(),
            self.at_once
        )
    }
}

impl Error for NoPlace {}
