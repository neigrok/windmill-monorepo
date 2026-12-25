use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

// Failures that repeat while their cause lasts, each told once a window, so an outage is one report, not one a request.
#[derive(Default)]
pub struct FailureWindow {
    told: Mutex<HashMap<&'static str, Instant>>,
}

impl FailureWindow {
    pub const LENGTH: Duration = Duration::from_secs(5 * 60);

    // Whether the failure of this name is to be told now: its first time, then again once a window has passed.
    pub fn opens(&self, failure: &'static str) -> bool {
        let now = Instant::now();
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        if told.get(failure).is_some_and(|at| now - *at < Self::LENGTH) {
            return false;
        }

        told.insert(failure, now);
        true
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::sleep;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_failure_is_told_at_once_then_once_a_window_whatever_else_fails_meanwhile() {
        let window = FailureWindow::default();
        let mut told = Vec::new();

        for minute in 0..12 {
            if window.opens("no-room") {
                told.push((minute, "no-room"));
            }
            if minute >= 3 && window.opens("no-place") {
                told.push((minute, "no-place"));
            }
            sleep(Duration::from_secs(60)).await;
        }

        assert_eq!(
            told,
            [
                (0, "no-room"),
                (3, "no-place"),
                (5, "no-room"),
                (8, "no-place"),
                (10, "no-room"),
            ]
        );
    }
}
