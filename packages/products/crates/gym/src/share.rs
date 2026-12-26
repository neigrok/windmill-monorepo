use std::fmt;
use std::time::Duration;

use crate::ids::{LogShareId, WorkoutId};
use crate::time::{EpochMillis, Period};

// What a link is opened by: whoever has it reads what it shares, so nothing prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct ShareToken(Box<str>);

impl ShareToken {
    pub const BYTES: usize = 32;
    // The longest text a link was ever given.
    pub const MOST_LETTERS: usize = 2 * ShareToken::BYTES;
    // How long a link opens what it was made for.
    pub const LIFETIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);

    pub fn new(text: &str) -> ShareToken {
        ShareToken(text.into())
    }

    // A token as a stranger sends it; none where no link could have been given one like it.
    pub fn sent(text: &str) -> Option<ShareToken> {
        let is_written_as_one =
            text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
        let could_be_one =
            is_written_as_one && (1..=ShareToken::MOST_LETTERS).contains(&text.len());

        could_be_one.then(|| ShareToken::new(text))
    }

    pub fn minted(bytes: &[u8; ShareToken::BYTES]) -> ShareToken {
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        ShareToken(hex.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ShareToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ShareToken(..)")
    }
}

// The link a workout is read by, one at most to a workout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkoutShare {
    workout: WorkoutId,
    token: ShareToken,
    expires_at: EpochMillis,
}

impl WorkoutShare {
    pub fn new(workout: WorkoutId, token: ShareToken, expires_at: EpochMillis) -> WorkoutShare {
        WorkoutShare {
            workout,
            token,
            expires_at,
        }
    }

    pub fn minted(workout: WorkoutId, token: ShareToken, now: EpochMillis) -> WorkoutShare {
        WorkoutShare::new(workout, token, now.after(ShareToken::LIFETIME))
    }

    pub fn workout(&self) -> &WorkoutId {
        &self.workout
    }

    pub fn token(&self) -> &ShareToken {
        &self.token
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.expires_at
    }

    pub fn is_live(&self, now: EpochMillis) -> bool {
        now < self.expires_at
    }
}

// Whether a link shows the log as it stood when the link was made, or as it stands when the link is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareMode {
    Snapshot,
    Live,
}

impl ShareMode {
    pub fn all() -> [ShareMode; 2] {
        [ShareMode::Snapshot, ShareMode::Live]
    }

    pub fn name(self) -> &'static str {
        match self {
            ShareMode::Snapshot => "snapshot",
            ShareMode::Live => "live",
        }
    }
}

// What a link opens of the log: the finished workouts, or those that began in a period.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareScope {
    All,
    Range(Period),
}

impl ShareScope {
    pub fn name(self) -> &'static str {
        match self {
            ShareScope::All => "all",
            ShareScope::Range(_) => "range",
        }
    }

    pub fn period(self) -> Period {
        match self {
            ShareScope::All => Period::WHOLE,
            ShareScope::Range(period) => period,
        }
    }
}

// The link a log is read by, under the id its maker gave it. A revoked one is kept, so that its id opens no other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogShare {
    id: LogShareId,
    token: ShareToken,
    mode: ShareMode,
    scope: ShareScope,
    created_at: EpochMillis,
    expires_at: EpochMillis,
    is_revoked: bool,
}

impl LogShare {
    pub fn new(
        id: LogShareId,
        token: ShareToken,
        mode: ShareMode,
        scope: ShareScope,
        created_at: EpochMillis,
        expires_at: EpochMillis,
    ) -> LogShare {
        LogShare {
            id,
            token,
            mode,
            scope,
            created_at,
            expires_at,
            is_revoked: false,
        }
    }

    pub fn id(&self) -> &LogShareId {
        &self.id
    }

    pub fn token(&self) -> &ShareToken {
        &self.token
    }

    pub fn mode(&self) -> ShareMode {
        self.mode
    }

    pub fn scope(&self) -> ShareScope {
        self.scope
    }

    pub fn created_at(&self) -> EpochMillis {
        self.created_at
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.expires_at
    }

    pub fn is_revoked(&self) -> bool {
        self.is_revoked
    }

    pub fn is_live(&self, now: EpochMillis) -> bool {
        !self.is_revoked && now < self.expires_at
    }

    pub fn with_revoked(self, is_revoked: bool) -> LogShare {
        LogShare { is_revoked, ..self }
    }
}
