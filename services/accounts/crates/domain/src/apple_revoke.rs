use std::future::Future;
use std::time::Duration;

use crate::clock::EpochMillis;
use crate::secrets::SealedSecret;
use crate::version::Version;

// What Apple made of a token it is to forget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevokeAnswer {
    // Forgotten now, or no longer known there.
    Settled,
    Refused(&'static str),
    // No key we have opens it, so Apple cannot be asked.
    Unsealable,
}

impl RevokeAnswer {
    pub fn word(self) -> &'static str {
        match self {
            Self::Settled => "settled",
            Self::Refused(word) => word,
            Self::Unsealable => "unsealable",
        }
    }
}

pub trait AppleRevoker: Send + Sync {
    fn revoke(
        &self,
        token: &SealedSecret,
        now: EpochMillis,
    ) -> impl Future<Output = RevokeAnswer> + Send;
}

// Apple's token of a door that is gone, which Apple is still to forget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleRevoke {
    id: i64,
    token: SealedSecret,
    owed_since: EpochMillis,
    attempts: i32,
    next_at: Option<EpochMillis>,
    reported_at: Option<EpochMillis>,
    version: Version,
}

impl AppleRevoke {
    pub const GIVEN_UP_AFTER: Duration = Duration::from_secs(30 * 24 * 60 * 60);
    const FIRST_WAIT: Duration = Duration::from_secs(60);
    const LONGEST_WAIT: Duration = Duration::from_secs(60 * 60);
    // A short outage at Apple's raises nothing.
    const QUIET: Duration = Duration::from_secs(5 * 60);

    pub fn stored(
        id: i64,
        token: SealedSecret,
        owed_since: EpochMillis,
        attempts: i32,
        next_at: Option<EpochMillis>,
        reported_at: Option<EpochMillis>,
        version: Version,
    ) -> Self {
        Self {
            id,
            token,
            owed_since,
            attempts,
            next_at,
            reported_at,
            version,
        }
    }

    pub fn id(&self) -> i64 {
        self.id
    }

    pub fn token(&self) -> &SealedSecret {
        &self.token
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

    pub fn version(&self) -> Version {
        self.version
    }

    // Hourly once it was owed for a while. One that no key opens answers alike each time, so a person hears of it once.
    pub fn is_to_report(&self, answer: RevokeAnswer, now: EpochMillis) -> bool {
        if now < self.owed_since.after(Self::QUIET) {
            return false;
        }

        match (answer, self.reported_at) {
            (RevokeAnswer::Settled, _) => false,
            (RevokeAnswer::Refused(_) | RevokeAnswer::Unsealable, None) => true,
            (RevokeAnswer::Refused(_), Some(last)) => now >= last.after(Self::LONGEST_WAIT),
            (RevokeAnswer::Unsealable, Some(_)) => false,
        }
    }

    // None once Apple has settled it.
    pub fn settle(self, answer: RevokeAnswer, now: EpochMillis) -> Option<Self> {
        if answer == RevokeAnswer::Settled {
            return None;
        }

        let doublings = u32::try_from(self.attempts).unwrap_or_default().min(6);
        let wait = (Self::FIRST_WAIT * 2_u32.pow(doublings)).min(Self::LONGEST_WAIT);
        let is_reported = self.is_to_report(answer, now);
        Some(Self {
            attempts: self.attempts.saturating_add(1),
            next_at: Some(now.after(wait)),
            reported_at: if is_reported {
                Some(now)
            } else {
                self.reported_at
            },
            ..self
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_revoke_waits_longer_each_time_and_is_reported_hourly_unless_no_key_opens_it() {
        let hour = 60 * 60 * 1_000;
        let told = |answer: RevokeAnswer| {
            let token = SealedSecret {
                key_id: "key".to_owned(),
                sealed: "sealed".to_owned(),
            };
            let owed_since = EpochMillis::new(0);
            let mut revoke =
                AppleRevoke::stored(1, token, owed_since, 0, None, None, Version::new(1));

            let mut asked_at = Vec::new();
            let mut reported_at = Vec::new();
            let mut now = owed_since;
            while now.get() < 4 * hour {
                asked_at.push(now.get() / 60_000);
                if revoke.is_to_report(answer, now) {
                    reported_at.push(now.get() / 60_000);
                }
                revoke = revoke.settle(answer, now).unwrap();
                now = revoke.next_at.unwrap();
            }
            (asked_at, reported_at)
        };

        let minutes = vec![0, 1, 3, 7, 15, 31, 63, 123, 183];
        assert_eq!(
            told(RevokeAnswer::Refused("invalid_client")),
            (minutes.clone(), vec![7, 123, 183])
        );
        assert_eq!(told(RevokeAnswer::Unsealable), (minutes, vec![7]));
    }
}
