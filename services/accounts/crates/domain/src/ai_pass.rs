use std::collections::HashMap;
use std::time::Duration;

use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::installation::InstallationId;

// What asks for a pass. `Server` is a service of ours, for an account's work in the background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassClient {
    Web,
    Ios,
    Android,
    Server,
}

impl PassClient {
    pub fn name(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Ios => "ios",
            Self::Android => "android",
            Self::Server => "server",
        }
    }
}

// What an account holds, as the AI service funds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassPlan {
    None,
    One,
    // Windmill One that nobody paid for: an owner's, or one bought in the sandbox alone.
    OwnerGranted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PassSubject {
    Account {
        account: AccountId,
        plan: PassPlan,
        // The device it asks from, where the account holds that.
        installation: Option<InstallationId>,
    },
    // An app nobody has signed in on, which holds no plan.
    Installation(InstallationId),
}

// What a pass states of its bearer to the AI service, which knows no accounts of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassClaims {
    subject: PassSubject,
    client: PassClient,
    issued_at: EpochMillis,
}

impl PassClaims {
    pub const LIFETIME: Duration = Duration::from_secs(10 * 60);

    pub fn new(subject: PassSubject, client: PassClient, now: EpochMillis) -> Self {
        Self {
            subject,
            client,
            issued_at: now,
        }
    }

    pub fn subject(&self) -> &PassSubject {
        &self.subject
    }

    pub fn client(&self) -> PassClient {
        self.client
    }

    pub fn issued_at(&self) -> EpochMillis {
        self.issued_at
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.issued_at.after(Self::LIFETIME)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseVerdict {
    Served,
    // The app is older than the AI service still understands.
    TooOld,
    Unknown,
}

// The uses a pass is given for, each with the oldest version of its wire that is still served.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServedUses(HashMap<String, i32>);

impl ServedUses {
    const MOST: usize = 32;
    const LONGEST_NAME: usize = 64;

    // None where there is no use, or one of them is not spelled as an app would.
    pub fn new(oldest: HashMap<String, i32>) -> Option<Self> {
        let is_name = |name: &str| {
            name.len() <= Self::LONGEST_NAME
                && name.starts_with(|first: char| first.is_ascii_lowercase())
                && name.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'-' | b'.')
                })
        };
        let is_whole = (1..=Self::MOST).contains(&oldest.len())
            && oldest.iter().all(|(name, version)| is_name(name) && *version > 0);
        is_whole.then_some(Self(oldest))
    }

    pub fn judge(&self, asked: &str, version: i32) -> UseVerdict {
        match self.0.get(asked) {
            None => UseVerdict::Unknown,
            Some(oldest) if version < *oldest => UseVerdict::TooOld,
            Some(_) => UseVerdict::Served,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_use_is_served_from_its_oldest_version_on() {
        let uses = |named: &[(&str, i32)]| {
            let named = named.iter().map(|(name, version)| ((*name).to_owned(), *version));
            ServedUses::new(named.collect())
        };
        let served = uses(&[("coach", 2), ("roadmap-coach.v2", 1)]).unwrap();

        assert_eq!(served.judge("coach", 1), UseVerdict::TooOld);
        assert_eq!(served.judge("coach", 2), UseVerdict::Served);
        assert_eq!(served.judge("talk", 9), UseVerdict::Unknown);
        for refused in [("", 1), ("2coach", 1), ("Coach", 1), ("coach", 0)] {
            assert_eq!(uses(&[refused]), None);
        }
        assert_eq!(uses(&[]), None);
    }
}
