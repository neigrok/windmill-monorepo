use std::cmp::Reverse;
use std::time::Duration;

use crate::account::{DisplayName, Email};
use crate::clock::EpochMillis;
use crate::door::{AppleToken, AppleTokens, Identity, Provider, ProviderAddress, Subject};
use crate::secrets::Digest;
use crate::version::Version;

// An Apple sign-in that found no account, kept while its person says whether to make one or to prove the one they have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleTicket {
    digest: Digest,
    subject: Subject,
    address: ProviderAddress,
    name: Option<DisplayName>,
    refresh_token: Option<AppleToken>,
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
        refresh_token: Option<AppleToken>,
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

    pub fn refresh_token(&self) -> Option<&AppleToken> {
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
    pub fn newest_refresh_tokens(&self, now: EpochMillis) -> AppleTokens {
        let mut live: Vec<&AppleTicket> =
            self.0.iter().filter(|ticket| ticket.is_live(now)).collect();
        live.sort_by_key(|ticket| Reverse(ticket.expires_at));

        live.into_iter()
            .map(|ticket| AppleTokens::new(ticket.refresh_token.clone()))
            .fold(AppleTokens::default(), AppleTokens::or)
    }

    pub fn spent(self, now: EpochMillis) -> Vec<AppleTicket> {
        self.0.into_iter().map(|ticket| ticket.spent(now)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door::AppleClient;
    use crate::secrets::SealedSecret;

    #[test]
    fn the_newest_live_token_of_each_client_is_found_and_a_spent_ticket_keeps_none() {
        let start = EpochMillis::new(1_000);
        let ticket = |name: &str, token: Option<(AppleClient, &str)>, now| {
            let email = Email::parse("john.doe@example.com").unwrap();
            let identity = Identity {
                provider: Provider::Apple,
                subject: Subject::parse("john-apple").unwrap(),
                address: None,
                name: None,
                refresh_token: token.map(|(client, token)| AppleToken {
                    client,
                    sealed: SealedSecret {
                        key_id: "big-key".to_owned(),
                        sealed: token.to_owned(),
                    },
                }),
            };
            let address = ProviderAddress::new(email, false);
            AppleTicket::new(Digest::new(name), &identity, &address, now)
        };
        let later = start.after(Duration::from_secs(60));
        let tickets = AppleTickets::new(vec![
            ticket("second", Some((AppleClient::App, "second")), later),
            ticket("first", Some((AppleClient::App, "first")), start),
            ticket("fourth", Some((AppleClient::Browser, "fourth")), start),
            ticket("third", None, later.after(Duration::from_secs(60))),
        ]);

        let newest = |now| {
            let tokens = tickets.newest_refresh_tokens(now);
            [tokens.app(), tokens.browser()].map(|token| token.map(|token| token.sealed.clone()))
        };
        let spent = tickets.clone().spent(later);

        assert_eq!(
            newest(later),
            [Some("second".to_owned()), Some("fourth".to_owned())]
        );
        assert_eq!(newest(later.after(AppleTicket::LIFETIME)), [None, None]);
        assert!(
            spent.iter().all(|ticket| ticket.refresh_token().is_none() && !ticket.is_live(later))
        );
    }
}
