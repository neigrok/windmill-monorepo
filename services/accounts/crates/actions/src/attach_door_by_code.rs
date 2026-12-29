use domain::account::Account;
use domain::arrival::Opening;
use domain::batch::Batch;
use domain::door::Provider;
use domain::secrets::{Digest, Token};
use domain::sign_in::CodeTry;

use crate::action::{Action, AttemptError, Workbench};
use crate::verify_code::TypedCode;

pub struct TicketedCode {
    pub ticket: Digest,
    // None where what was typed is no address, which no code was sent to.
    pub typed: Option<TypedCode>,
}

#[derive(Debug)]
pub enum TicketedOutcome {
    SignedIn { account: Account, token: Token },
    // The ticket is judged before the code, and a code beside a dead one costs no try.
    TicketExpired,
    CodeRefused,
    NoAccount,
    Taken,
    Erasing,
}

// The person has an account already: a mailed code proves it, and their waiting Apple sign-in becomes a door to it.
pub struct AttachDoorByCode {
    workbench: Workbench,
}

impl AttachDoorByCode {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for AttachDoorByCode {
    type Input = TicketedCode;
    type Outcome = TicketedOutcome;

    async fn attempt(&self, request: &TicketedCode) -> Result<TicketedOutcome, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let ticket = database.apple_tickets().find(&request.ticket).await?;
        let Some(ticket) = ticket.filter(|ticket| ticket.is_live(now)) else {
            return Ok(TicketedOutcome::TicketExpired);
        };
        let Some(typed) = &request.typed else {
            return Ok(TicketedOutcome::CodeRefused);
        };

        let mailbox = database.sign_in_mails().find_mailbox(&typed.email).await?;
        let spent = match mailbox.try_code(&typed.code, now) {
            CodeTry::Right(spent) => spent,
            CodeTry::Wrong(tried) => {
                let mut batch = Batch::new();
                batch.save_mail(tried);
                database.commit(&batch, now).await?;
                return Ok(TicketedOutcome::CodeRefused);
            }
            CodeTry::NoneWaiting => return Ok(TicketedOutcome::CodeRefused),
        };

        // The code is spent though it opens nothing, and the ticket waits for another address.
        let Some(found) = database.accounts().find_by_email(spent.email()).await? else {
            let mut batch = Batch::new();
            batch.save_mail(spent);
            database.commit(&batch, now).await?;
            return Ok(TicketedOutcome::NoAccount);
        };
        let standing = database.doors().find(Provider::Apple, ticket.subject()).await?;
        let Ok(door) = ticket.identity().door_to(found.id(), standing) else {
            let mut batch = Batch::new();
            batch.save_mail(spent);
            database.commit(&batch, now).await?;
            return Ok(TicketedOutcome::Taken);
        };

        let arrival = self.workbench.arrival(&typed.user_agent, spent.fork_source());
        let token = arrival.token.clone();
        match arrival.enter(found, now) {
            Opening::SignedIn { account, mut batch } => {
                batch.save_mail(spent);
                batch.save_door(door);
                batch.save_ticket(ticket.spent(now));
                database.commit(&batch, now).await?;
                Ok(TicketedOutcome::SignedIn { account, token })
            }
            Opening::Erasing { batch } => {
                database.commit(&batch, now).await?;
                Ok(TicketedOutcome::Erasing)
            }
        }
    }
}
