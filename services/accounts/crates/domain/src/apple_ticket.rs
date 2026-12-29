use std::time::Duration;

use crate::account::{DisplayName, Email};
use crate::clock::EpochMillis;
use crate::door::{Identity, Provider, ProviderAddress, Subject};
use crate::secrets::{Digest, SealedSecret};
use crate::version::Version;

// An Apple sign-in that found no account, kept while its person says whether to make one or to prove the one they have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleTicket {
    digest: Digest,
    subject: Subject,
    address: ProviderAddress,
    name: Option<DisplayName>,
    refresh_token: Option<SealedSecret>,
    expires_at: EpochMillis,
    spent_at: Option<EpochMillis>,
    version: Version,
}

impl AppleTicket {
    pub const LIFETIME: Duration = Duration::from_secs(15 * 60);

    pub fn new(
        digest: Digest,
        identity: &Identity,
        address: &ProviderAddress,
        now: EpochMillis,
    ) -> Self {
        Self {
            digest,
            subject: identity.subject.clone(),
            address: address.clone(),
            name: identity.name.clone(),
            refresh_token: identity.refresh_token.clone(),
            expires_at: now.after(Self::LIFETIME),
            spent_at: None,
            version: Version::NEW,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stored(
        digest: Digest,
        subject: Subject,
        address: ProviderAddress,
        name: Option<DisplayName>,
        refresh_token: Option<SealedSecret>,
        expires_at: EpochMillis,
        spent_at: Option<EpochMillis>,
        version: Version,
    ) -> Self {
        Self {
            digest,
            subject,
            address,
            name,
            refresh_token,
            expires_at,
            spent_at,
            version,
        }
    }

    pub fn digest(&self) -> &Digest {
        &self.digest
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn address(&self) -> &ProviderAddress {
        &self.address
    }

    pub fn email(&self) -> &Email {
        self.address.email()
    }

    pub fn name(&self) -> Option<&DisplayName> {
        self.name.as_ref()
    }

    pub fn refresh_token(&self) -> Option<&SealedSecret> {
        self.refresh_token.as_ref()
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.expires_at
    }

    pub fn spent_at(&self) -> Option<EpochMillis> {
        self.spent_at
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn is_live(&self, now: EpochMillis) -> bool {
        self.spent_at.is_none() && now < self.expires_at
    }

    pub fn identity(&self) -> Identity {
        Identity {
            provider: Provider::Apple,
            subject: self.subject.clone(),
            address: Some(self.address.clone()),
            name: self.name.clone(),
            refresh_token: self.refresh_token.clone(),
        }
    }

    // The refresh token is the door's by now, or nobody's.
    pub fn spent(self, now: EpochMillis) -> Self {
        Self {
            refresh_token: None,
            spent_at: Some(now),
            ..self
        }
    }
}

// Every unspent ticket of one Apple identity: several where its person began again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleTickets(Vec<AppleTicket>);

impl AppleTickets {
    pub fn new(tickets: Vec<AppleTicket>) -> Self {
        Self(tickets)
    }

    // Apple redeems a code once, so the token of a sign-in that was left waiting is in its ticket alone.
    pub fn newest_refresh_token(&self, now: EpochMillis) -> Option<SealedSecret> {
        self.0
            .iter()
            .filter(|ticket| ticket.is_live(now))
            .filter(|ticket| ticket.refresh_token.is_some())
            .max_by_key(|ticket| ticket.expires_at)
            .and_then(|ticket| ticket.refresh_token.clone())
    }

    pub fn spent(self, now: EpochMillis) -> Vec<AppleTicket> {
        self.0.into_iter().map(|ticket| ticket.spent(now)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_live_ticket_that_has_a_token_gives_it_and_a_spent_one_keeps_none() {
        let start = EpochMillis::new(1_000);
        let ticket = |name: &str, token: Option<&str>, now| {
            let email = Email::parse("john.doe@example.com").unwrap();
            let identity = Identity {
                provider: Provider::Apple,
                subject: Subject::parse("john-apple").unwrap(),
                address: None,
                name: None,
                refresh_token: token.map(|token| SealedSecret {
                    key_id: "big-key".to_owned(),
                    sealed: token.to_owned(),
                }),
            };
            let address = ProviderAddress::new(email, false);
            AppleTicket::new(Digest::new(name), &identity, &address, now)
        };
        let later = start.after(Duration::from_secs(60));
        let tickets = AppleTickets::new(vec![
            ticket("second", Some("second"), later),
            ticket("first", Some("first"), start),
            ticket("third", None, later.after(Duration::from_secs(60))),
        ]);

        let newest = |now| tickets.newest_refresh_token(now).map(|token| token.sealed);
        let spent = tickets.clone().spent(later);

        assert_eq!(newest(later), Some("second".to_owned()));
        assert_eq!(newest(later.after(AppleTicket::LIFETIME)), None);
        assert!(
            spent.iter().all(|ticket| ticket.refresh_token().is_none() && !ticket.is_live(later))
        );
    }
}
