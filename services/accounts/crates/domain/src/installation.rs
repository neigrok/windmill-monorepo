use std::time::Duration;

use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::secrets::{Digest, Token};
use crate::version::Version;

// An installation as the AI service knows it, which is told no credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallationId(String);

impl InstallationId {
    pub fn new(credential: &Digest) -> Self {
        Self(format!("installation_{}", credential.as_str()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// An app on one device, which may ask an AI service while nobody is signed in on it. The first account to sign in takes it for good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installation {
    credential: Digest,
    created_at: EpochMillis,
    account: Option<AccountId>,
    version: Version,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Binding {
    Bound(Installation),
    // It was this account's before.
    Known,
    Anothers,
}

impl Installation {
    pub fn new(credential: Digest, now: EpochMillis) -> Self {
        Self {
            credential,
            created_at: now,
            account: None,
            version: Version::NEW,
        }
    }

    pub fn stored(
        credential: Digest,
        created_at: EpochMillis,
        account: Option<AccountId>,
        version: Version,
    ) -> Self {
        Self {
            credential,
            created_at,
            account,
            version,
        }
    }

    // A credential as this service makes one, by its digest.
    pub fn parse_credential(sent: &str) -> Option<Digest> {
        let is_whole = sent.len() == Token::LETTERS
            && sent.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        is_whole.then(|| Digest::new(sent))
    }

    pub fn id(&self) -> InstallationId {
        InstallationId::new(&self.credential)
    }

    pub fn credential(&self) -> &Digest {
        &self.credential
    }

    pub fn created_at(&self) -> EpochMillis {
        self.created_at
    }

    pub fn account(&self) -> Option<AccountId> {
        self.account
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn bound(self, account: AccountId) -> Binding {
        match self.account {
            None => Binding::Bound(Self {
                account: Some(account),
                ..self
            }),
            Some(holder) if holder == account => Binding::Known,
            Some(_) => Binding::Anothers,
        }
    }
}

// What a network is counted for, each in windows of its own length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkUse {
    Installing,
    AskingForPass,
}

impl NetworkUse {
    pub fn window(self) -> Duration {
        match self {
            Self::Installing => Duration::from_secs(24 * 60 * 60),
            Self::AskingForPass => Duration::from_secs(60 * 60),
        }
    }
}

// What one network may do until its window ends. It is named by a keyed digest, so no address is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkAllowance {
    pub network: Digest,
    pub ends_at: EpochMillis,
    pub most: i32,
}

// How much of its allowance a network has used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkCount {
    network: Digest,
    ends_at: EpochMillis,
    used: i32,
    version: Version,
}

impl NetworkCount {
    pub fn new(allowance: &NetworkAllowance) -> Self {
        Self {
            network: allowance.network.clone(),
            ends_at: allowance.ends_at,
            used: 0,
            version: Version::NEW,
        }
    }

    pub fn stored(network: Digest, ends_at: EpochMillis, used: i32, version: Version) -> Self {
        Self {
            network,
            ends_at,
            used,
            version,
        }
    }

    pub fn network(&self) -> &Digest {
        &self.network
    }

    pub fn ends_at(&self) -> EpochMillis {
        self.ends_at
    }

    pub fn used(&self) -> i32 {
        self.used
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // None once the allowance is used up.
    pub fn with_one_more(self, allowance: &NetworkAllowance) -> Option<Self> {
        (self.used < allowance.most).then(|| Self {
            used: self.used + 1,
            ..self
        })
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn an_installation_is_the_first_accounts_for_good() {
        let john = AccountId::new(Uuid::from_u128(1));
        let jane = AccountId::new(Uuid::from_u128(2));
        let credential = Installation::parse_credential(&"a".repeat(43)).unwrap();
        let new = Installation::new(credential, EpochMillis::new(1_800_000_000_000));

        let Binding::Bound(bound) = new.bound(john) else {
            panic!("an installation nobody holds is bound");
        };

        assert_eq!(bound.account(), Some(john));
        assert_eq!(bound.clone().bound(john), Binding::Known);
        assert_eq!(bound.bound(jane), Binding::Anothers);
        for sent in [
            "",
            &"a".repeat(42),
            &"a".repeat(44),
            &format!("{}+", "a".repeat(42)),
        ] {
            assert_eq!(Installation::parse_credential(sent), None);
        }
    }
}
