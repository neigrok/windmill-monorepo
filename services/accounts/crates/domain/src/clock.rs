use std::time::Duration;

// An instant in milliseconds since the Unix epoch, as every row and every answer holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EpochMillis(i64);

impl EpochMillis {
    // Requests sent together are one use, so what they use is written once.
    pub const ONE_USE: Duration = Duration::from_secs(60);

    pub fn new(millis: i64) -> Self {
        Self(millis)
    }

    pub fn get(self) -> i64 {
        self.0
    }

    pub fn after(self, wait: Duration) -> Self {
        Self(self.0.saturating_add(wait.as_millis() as i64))
    }

    pub fn before(self, wait: Duration) -> Self {
        Self(self.0.saturating_sub(wait.as_millis() as i64))
    }
}

pub trait Clock: Send + Sync {
    fn now(&self) -> EpochMillis;
}
