use std::error::Error;
use std::fmt;

use crate::account::{AccountId, DisplayName, Email};
use crate::secrets::SealedSecret;
use crate::version::Version;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Apple,
    Google,
}

impl Provider {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "apple" => Some(Self::Apple),
            "google" => Some(Self::Google),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Apple => "apple",
            Self::Google => "google",
        }
    }
}

// Whom a provider knows a person as. It never changes, where their address may.
#[derive(Clone, PartialEq, Eq)]
pub struct Subject(String);

impl Subject {
    pub const MOST_BYTES: usize = 255;

    pub fn parse(subject: &str) -> Option<Self> {
        let is_named = !subject.is_empty() && subject.len() <= Self::MOST_BYTES;
        is_named.then(|| Self(subject.to_owned()))
    }

    pub fn stored(subject: String) -> Self {
        Self(subject)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Subject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Subject(..)")
    }
}

// An address a provider has verified. A relay sends mail on to one the person has kept to themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderAddress {
    email: Email,
    is_relay: bool,
}

impl ProviderAddress {
    pub fn new(email: Email, is_relay: bool) -> Self {
        Self {
            is_relay: is_relay || email.is_relay(),
            email,
        }
    }

    pub fn email(&self) -> &Email {
        &self.email
    }

    pub fn is_relay(&self) -> bool {
        self.is_relay
    }
}

// A provider's word on who a person is, once it was checked. The address may be left out, and the name comes once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub provider: Provider,
    pub subject: Subject,
    pub address: Option<ProviderAddress>,
    pub name: Option<DisplayName>,
    pub refresh_token: Option<SealedSecret>,
}

impl Identity {
    // The door this identity opens the account by: the one that stands, or a new one at the address the provider named.
    pub fn door_to(&self, account: AccountId, standing: Option<Door>) -> Result<Door, DoorRefused> {
        if let Some(door) = standing {
            if door.account != account {
                return Err(DoorRefused::OpensAnother);
            }
            return Ok(Door {
                refresh_token: self.refresh_token.clone().or(door.refresh_token),
                ..door
            });
        }

        let address = self.address.clone().ok_or(DoorRefused::NoAddress)?;
        Ok(Door {
            provider: self.provider,
            subject: self.subject.clone(),
            account,
            address,
            refresh_token: self.refresh_token.clone(),
            version: Version::NEW,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorRefused {
    // Accounts never merge, so a door stays with the one it was made for.
    OpensAnother,
    NoAddress,
}

impl fmt::Display for DoorRefused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpensAnother => formatter.write_str("the identity opens another account"),
            Self::NoAddress => formatter.write_str("the provider named no address for the door"),
        }
    }
}

impl Error for DoorRefused {}

// A provider's identity that opens an account beside its mail. Its address is the one it came with, and opens nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Door {
    provider: Provider,
    subject: Subject,
    account: AccountId,
    address: ProviderAddress,
    refresh_token: Option<SealedSecret>,
    version: Version,
}

impl Door {
    pub fn stored(
        provider: Provider,
        subject: Subject,
        account: AccountId,
        address: ProviderAddress,
        refresh_token: Option<SealedSecret>,
        version: Version,
    ) -> Self {
        Self {
            provider,
            subject,
            account,
            address,
            refresh_token,
            version,
        }
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn account(&self) -> AccountId {
        self.account
    }

    pub fn address(&self) -> &ProviderAddress {
        &self.address
    }

    pub fn refresh_token(&self) -> Option<&SealedSecret> {
        self.refresh_token.as_ref()
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // A token the door has already is the newer one.
    pub fn or_refresh_token(self, token: Option<SealedSecret>) -> Self {
        Self {
            refresh_token: self.refresh_token.or(token),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn token(name: &str) -> SealedSecret {
        SealedSecret {
            key_id: "big-key".to_owned(),
            sealed: name.to_owned(),
        }
    }

    #[test]
    fn an_identity_opens_its_own_door_or_a_new_one_at_its_address_and_never_anothers() {
        let john = AccountId::new(Uuid::from_u128(1));
        let jane = AccountId::new(Uuid::from_u128(2));
        let email = Email::parse("john@privaterelay.appleid.com").unwrap();
        let first = Identity {
            provider: Provider::Apple,
            subject: Subject::parse("john-apple").unwrap(),
            address: Some(ProviderAddress::new(email, false)),
            name: None,
            refresh_token: Some(token("first")),
        };
        let tokenless = Identity {
            address: None,
            refresh_token: None,
            ..first.clone()
        };
        let renewed = Identity {
            refresh_token: Some(token("second")),
            ..tokenless.clone()
        };

        let door = first.door_to(john, None).unwrap();
        let kept = tokenless.door_to(john, Some(door.clone())).unwrap();
        let replaced = renewed.door_to(john, Some(door.clone())).unwrap();

        assert!(door.address().is_relay());
        assert_eq!(kept, door);
        assert_eq!(replaced.refresh_token(), Some(&token("second")));
        assert_eq!(
            first.door_to(jane, Some(door)),
            Err(DoorRefused::OpensAnother)
        );
        assert_eq!(tokenless.door_to(john, None), Err(DoorRefused::NoAddress));
    }
}
