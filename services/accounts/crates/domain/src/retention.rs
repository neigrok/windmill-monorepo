use std::time::Duration;

// How long what people did and said here is kept. None is for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetentionWindows {
    pub events: Option<Duration>,
    pub feedback: Option<Duration>,
    pub server_errors: Option<Duration>,
}

impl RetentionWindows {
    pub const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    pub const EVENT_DAYS: u32 = 180;
    pub const FEEDBACK_DAYS: u32 = 365;
    pub const SERVER_ERROR_DAYS: u32 = 180;
}
