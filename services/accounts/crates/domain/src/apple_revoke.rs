use std::future::Future;
use std::time::Duration;

use crate::clock::EpochMillis;
use crate::debt::Debt;
use crate::door::AppleToken;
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
        token: &AppleToken,
        now: EpochMillis,
    ) -> impl Future<Output = RevokeAnswer> + Send;
}

// Apple's token of a door that is gone, which Apple is still to forget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleRevoke {
    id: i64,
    token: AppleToken,
    debt: Debt,
    version: Version,
}

impl AppleRevoke {
    pub const GIVEN_UP_AFTER: Duration = Duration::from_secs(30 * 24 * 60 * 60);

    pub fn stored(id: i64, token: AppleToken, debt: Debt, version: Version) -> Self {
        Self {
            id,
            token,
            debt,
            version,
        }
    }

    pub fn id(&self) -> i64 {
        self.id
    }

    pub fn token(&self) -> &AppleToken {
        &self.token
    }

    pub fn debt(&self) -> &Debt {
        &self.debt
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // One that no key opens answers alike each time, so a person hears of it once.
    pub fn is_to_report(&self, answer: RevokeAnswer, now: EpochMillis) -> bool {
        match answer {
            RevokeAnswer::Settled => false,
            RevokeAnswer::Refused(_) => self.debt.is_to_report(now),
            RevokeAnswer::Unsealable => {
                self.debt.reported_at().is_none() && self.debt.is_to_report(now)
            }
        }
    }

    // None once Apple has settled it.
    pub fn settle(self, answer: RevokeAnswer, now: EpochMillis) -> Option<Self> {
        match answer {
            RevokeAnswer::Settled => None,
            RevokeAnswer::Refused(_) | RevokeAnswer::Unsealable => Some(Self {
                debt: self.debt.after_attempt(now),
                ..self
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door::AppleClient;
    use crate::secrets::SealedSecret;

    #[test]
    fn a_revoke_waits_longer_each_time_and_is_reported_hourly_unless_no_key_opens_it() {
        let hour = 60 * 60 * 1_000;
        let told = |answer: RevokeAnswer| {
            let token = AppleToken {
                client: AppleClient::App,
                sealed: SealedSecret {
                    key_id: "key".to_owned(),
                    sealed: "sealed".to_owned(),
                },
            };
            let owed_since = EpochMillis::new(0);
            let debt = Debt::new(owed_since);
            let mut revoke = AppleRevoke::stored(1, token, debt, Version::new(1));

            let mut asked_at = Vec::new();
            let mut reported_at = Vec::new();
            let mut now = owed_since;
            while now.get() < 4 * hour {
                asked_at.push(now.get() / 60_000);
                if revoke.is_to_report(answer, now) {
                    reported_at.push(now.get() / 60_000);
                }
                revoke = revoke.settle(answer, now).unwrap();
                now = revoke.debt.next_at().unwrap();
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
