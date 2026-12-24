use std::time::Duration;

// How long each step of an exchange is waited for, its constant unless a test shortens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waits {
    body: Duration,
    introduction: Duration,
    reach: Duration,
    answer: Duration,
}

impl Waits {
    // The edge sends a body once it has all of it, so a slow client is waited for there.
    pub const BODY: Duration = Duration::from_secs(10);

    // How long a service that is down is tried for as a client connects, which waits for few seconds itself.
    pub const INTRODUCTION: Duration = Duration::from_secs(2);

    // And for its tools or a call, so that a deploy's restart is a wait and not a refusal.
    pub const REACH: Duration = Duration::from_secs(10);

    // When an answer is given up, counted from the request's head: the rest of the minute an exchange has is for the word of it.
    pub const ANSWER: Duration = Duration::from_secs(50);

    pub fn new() -> Self {
        Self {
            body: Self::BODY,
            introduction: Self::INTRODUCTION,
            reach: Self::REACH,
            answer: Self::ANSWER,
        }
    }

    pub fn with_body(self, body: Duration) -> Self {
        Self { body, ..self }
    }

    pub fn with_introduction(self, introduction: Duration) -> Self {
        Self {
            introduction,
            ..self
        }
    }

    pub fn with_reach(self, reach: Duration) -> Self {
        Self { reach, ..self }
    }

    pub fn with_answer(self, answer: Duration) -> Self {
        Self { answer, ..self }
    }

    pub fn body(&self) -> Duration {
        self.body
    }

    pub fn introduction(&self) -> Duration {
        self.introduction
    }

    pub fn reach(&self) -> Duration {
        self.reach
    }

    pub fn answer(&self) -> Duration {
        self.answer
    }
}

impl Default for Waits {
    fn default() -> Self {
        Self::new()
    }
}
