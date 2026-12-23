use std::fmt;
use std::time::Duration;

use crate::ids::WorkoutId;
use crate::time::EpochMillis;

// What a link is opened by: whoever has it reads what it shares, so nothing prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct ShareToken(Box<str>);

impl ShareToken {
    pub const BYTES: usize = 32;

    pub fn new(text: &str) -> ShareToken {
        ShareToken(text.into())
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
    pub const LIFETIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);

    pub fn new(workout: WorkoutId, token: ShareToken, expires_at: EpochMillis) -> WorkoutShare {
        WorkoutShare {
            workout,
            token,
            expires_at,
        }
    }

    pub fn minted(workout: WorkoutId, token: ShareToken, now: EpochMillis) -> WorkoutShare {
        WorkoutShare::new(workout, token, now.after(WorkoutShare::LIFETIME))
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
