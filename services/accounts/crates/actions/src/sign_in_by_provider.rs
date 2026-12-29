use domain::account::Account;
use domain::apple_ticket::AppleTicket;
use domain::arrival::Opening;
use domain::batch::Batch;
use domain::clock::EpochMillis;
use domain::door::{Identity, Provider};
use domain::secrets::Token;
use domain::session::UserAgent;

use crate::action::{Action, AttemptError, Workbench};

pub struct ProviderVisit {
    pub identity: Identity,
    pub user_agent: UserAgent,
}

#[derive(Debug)]
pub struct ProviderSignIn {
    pub account: Account,
    pub token: Token,
    pub is_new: bool,
    // The provider keeps the person's own address to itself.
    pub is_private: bool,
}

#[derive(Debug)]
pub enum ProviderOutcome {
    SignedIn(ProviderSignIn),
    // Nothing is made until the person answers whether they have an account already.
    Ticketed {
        ticket: Token,
        expires_at: EpochMillis,
    },
    Refused,
    Erasing,
}

// An identity opens the account its door was made for, and with no door the one at its address, which it then has a door to.
pub struct SignInByProvider {
    workbench: Workbench,
}

impl SignInByProvider {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for SignInByProvider {
    type Input = ProviderVisit;
    type Outcome = ProviderOutcome;

    async fn attempt(&self, visit: &ProviderVisit) -> Result<ProviderOutcome, AttemptError> {
        let database = &self.workbench.database;
        let identity = &visit.identity;
        let standing = database.doors().find(identity.provider, &identity.subject).await?;
        let found = match (&standing, &identity.address) {
            (Some(door), _) => database.accounts().find(door.account()).await?,
            (None, Some(address)) => database.accounts().find_by_email(address.email()).await?,
            (None, None) => None,
        };

        let now = self.workbench.clock.now();
        let is_new = found.is_none();
        let arrival = self.workbench.arrival(&visit.user_agent, None);
        let token = arrival.token.clone();
        let opening = match (found, &identity.address, identity.provider) {
            (Some(account), _, _) => arrival.enter(account, now),
            (None, None, _) => return Ok(ProviderOutcome::Refused),
            (None, Some(address), Provider::Google) => {
                arrival.join(address.email().clone(), identity.name.clone(), now)
            }
            (None, Some(address), Provider::Apple) => {
                let ticket = AppleTicket::new(token.digest(), identity, address, now);
                let expires_at = ticket.expires_at();
                let mut batch = Batch::new();
                batch.save_ticket(ticket);
                database.commit(&batch, now).await?;
                return Ok(ProviderOutcome::Ticketed {
                    ticket: token,
                    expires_at,
                });
            }
        };

        match opening {
            Opening::SignedIn { account, mut batch } => {
                let Ok(door) = identity.door_to(account.id(), standing) else {
                    return Ok(ProviderOutcome::Refused);
                };
                batch.save_door(door);
                database.commit(&batch, now).await?;

                let is_private = match &identity.address {
                    Some(address) => address.is_relay(),
                    None => account.email().is_relay(),
                };
                Ok(ProviderOutcome::SignedIn(ProviderSignIn {
                    account,
                    token,
                    is_new,
                    is_private,
                }))
            }
            Opening::Erasing { batch } => {
                database.commit(&batch, now).await?;
                Ok(ProviderOutcome::Erasing)
            }
        }
    }
}
