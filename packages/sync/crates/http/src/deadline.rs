use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

// When a connection must have moved on, or is dropped: at every instant of its life it has one. Idle, it
// must have sent a whole head, and with exchanges under way, taken the whole answer to the oldest.
pub struct Deadline {
    due: watch::Sender<Due>,
    idle: Duration,
    exchange: Duration,
}

#[derive(Clone, Copy)]
struct Due {
    instant: Instant,
    exchanges: usize,
}

impl Deadline {
    pub fn new(idle: Duration, exchange: Duration) -> Self {
        let due = Due {
            instant: Instant::now() + idle,
            exchanges: 0,
        };
        Self {
            due: watch::Sender::new(due),
            idle,
            exchange,
        }
    }

    // From a request's head until the last byte of its answer has left. One sent before the answer ahead of
    // it has left puts nothing off.
    pub fn begin(self: &Arc<Self>) -> UnderWay {
        self.due.send_modify(|due| {
            if due.exchanges == 0 {
                due.instant = Instant::now() + self.exchange;
            }
            due.exchanges += 1;
        });
        UnderWay {
            deadline: Arc::clone(self),
        }
    }

    pub async fn passed(&self) {
        let mut due = self.due.subscribe();
        loop {
            let instant = due.borrow_and_update().instant;
            if timeout_at(instant, due.changed()).await.is_err() {
                return;
            }
        }
    }
}

// An exchange while it lasts.
pub struct UnderWay {
    deadline: Arc<Deadline>,
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        let Deadline {
            due,
            idle,
            exchange,
        } = &*self.deadline;

        due.send_modify(|due| {
            due.exchanges -= 1;
            let left = if due.exchanges == 0 { idle } else { exchange };
            due.instant = Instant::now() + *left;
        });
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::sleep;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_connection_has_until_its_oldest_exchange_must_end_whatever_it_sends_after_it() {
        let began = Instant::now();
        let deadline = Arc::new(Deadline::new(
            Duration::from_secs(150),
            Duration::from_secs(60),
        ));

        let first = deadline.begin();
        sleep(Duration::from_secs(40)).await;
        let second = deadline.begin();
        deadline.passed().await;
        assert_eq!(began.elapsed(), Duration::from_secs(60));

        drop(first);
        deadline.passed().await;
        assert_eq!(began.elapsed(), Duration::from_secs(120));

        drop(second);
        deadline.passed().await;
        assert_eq!(began.elapsed(), Duration::from_secs(270));
    }
}
