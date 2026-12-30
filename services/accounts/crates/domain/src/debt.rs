use std::time::Duration;

use crate::clock::EpochMillis;

// What another service is still to take: since when, how often it was brought, and when it is brought next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Debt {
    since: EpochMillis,
    attempts: i32,
    // None where it waits for no time.
    next_at: Option<EpochMillis>,
    reported_at: Option<EpochMillis>,
}

impl Debt {
    const FIRST_WAIT: Duration = Duration::from_secs(60);
    const LONGEST_WAIT: Duration = Duration::from_secs(60 * 60);
    // A short outage over there raises nothing.
    const QUIET: Duration = Duration::from_secs(5 * 60);

    pub fn new(since: EpochMillis) -> Self {
        Self::stored(since, 0, None, None)
    }

    pub fn stored(
        since: EpochMillis,
        attempts: i32,
        next_at: Option<EpochMillis>,
        reported_at: Option<EpochMillis>,
    ) -> Self {
        Self {
            since,
            attempts,
            next_at,
            reported_at,
        }
    }

    pub fn since(&self) -> EpochMillis {
        self.since
    }

    pub fn attempts(&self) -> i32 {
        self.attempts
    }

    pub fn next_at(&self) -> Option<EpochMillis> {
        self.next_at
    }

    pub fn reported_at(&self) -> Option<EpochMillis> {
        self.reported_at
    }

    // Whether an attempt that failed now is a fault to report: hourly, once it was owed for a while.
    pub fn is_to_report(&self, now: EpochMillis) -> bool {
        let is_old = now >= self.since.after(Self::QUIET);
        is_old && self.reported_at.is_none_or(|last| now >= last.after(Self::LONGEST_WAIT))
    }

    // An attempt under way keeps it from any other until then.
    pub fn held_until(self, until: EpochMillis) -> Self {
        Self {
            next_at: Some(until),
            ..self
        }
    }

    pub fn due_at_once(self) -> Self {
        Self {
            next_at: None,
            ..self
        }
    }

    pub fn after_attempt(self, now: EpochMillis) -> Self {
        let doublings = u32::try_from(self.attempts).unwrap_or_default().min(6);
        let wait = (Self::FIRST_WAIT * 2_u32.pow(doublings)).min(Self::LONGEST_WAIT);
        let reported_at = if self.is_to_report(now) {
            Some(now)
        } else {
            self.reported_at
        };

        Self {
            since: self.since,
            attempts: self.attempts.saturating_add(1),
            next_at: Some(now.after(wait)),
            reported_at,
        }
    }
}
