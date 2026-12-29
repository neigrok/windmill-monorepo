use domain::arrival::Opening;
use domain::batch::Batch;
use domain::door::Provider;
use domain::secrets::Digest;
use domain::session::UserAgent;

use crate::action::{Action, AttemptError, Workbench};
use crate::sign_in_by_provider::ProviderSignIn;

pub struct AnsweredTicket {
    pub ticket: Digest,
    pub user_agent: UserAgent,
}

#[derive(Debug)]
pub enum TicketOutcome {
    SignedIn(ProviderSignIn),
    Expired,
    // The Apple ID was given a door to another account meanwhile.
    Taken,
    Erasing,
}

// The person has no account yet, so their waiting Apple sign-in makes one.
pub struct CreateAppleAccount {
    workbench: Workbench,
}

impl CreateAppleAccount {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for CreateAppleAccount {
    type Input = AnsweredTicket;
    type Outcome = TicketOutcome;

    async fn attempt(&self, answered: &AnsweredTicket) -> Result<TicketOutcome, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let ticket = database.apple_tickets().find(&answered.ticket).await?;
        let Some(ticket) = ticket.filter(|ticket| ticket.is_live(now)) else {
            return Ok(TicketOutcome::Expired);
        };

        let arrival = self.workbench.arrival(&answered.user_agent, None);
        let token = arrival.token.clone();
        if let Some(account) = database.accounts().find_by_email(ticket.email()).await? {
            return match arrival.enter(account, now) {
                Opening::Erasing { batch } => {
                    database.commit(&batch, now).await?;
                    Ok(TicketOutcome::Erasing)
                }
                // The address has an account by now, which the next Apple sign-in opens.
                Opening::SignedIn { .. } => {
                    let mut batch = Batch::new();
                    batch.save_ticket(ticket.spent(now));
                    database.commit(&batch, now).await?;
                    Ok(TicketOutcome::Expired)
                }
            };
        }

        let identity = ticket.identity();
        let is_private = ticket.address().is_relay();
        let opening = arrival.join(ticket.email().clone(), identity.name.clone(), now);
        let Opening::SignedIn { account, mut batch } = opening else {
            return Ok(TicketOutcome::Erasing);
        };

        let standing = database.doors().find(Provider::Apple, ticket.subject()).await?;
        let Ok(door) = identity.door_to(account.id(), standing) else {
            // Saved as it was, so where another answer spent it meanwhile this one begins again and finds it expired.
            let mut batch = Batch::new();
            batch.save_ticket(ticket);
            database.commit(&batch, now).await?;
            return Ok(TicketOutcome::Taken);
        };

        let waiting = database.apple_tickets().find_unspent(ticket.subject()).await?;
        batch.save_door(door.or_refresh_tokens(waiting.newest_refresh_tokens(now)));
        for spent in waiting.spent(now) {
            batch.save_ticket(spent);
        }
        database.commit(&batch, now).await?;

        Ok(TicketOutcome::SignedIn(ProviderSignIn {
            account,
            token,
            is_new: true,
            is_private,
        }))
    }
}
