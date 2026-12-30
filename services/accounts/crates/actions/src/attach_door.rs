use domain::account::AccountId;
use domain::apple_ticket::AppleTickets;
use domain::batch::Batch;
use domain::door::{DoorRefused, Identity, Provider};

use crate::action::{Action, AttemptError, Workbench};

pub struct DoorRequest {
    pub account: AccountId,
    pub identity: Identity,
}

// Gives an account a door more: its person is signed in, and has proven the identity too.
pub struct AttachDoor {
    workbench: Workbench,
}

impl AttachDoor {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for AttachDoor {
    type Input = DoorRequest;
    type Outcome = Result<(), DoorRefused>;

    async fn attempt(
        &self,
        request: &DoorRequest,
    ) -> Result<Result<(), DoorRefused>, AttemptError> {
        let database = &self.workbench.database;
        let identity = &request.identity;
        let standing = database.doors().find(identity.provider, &identity.subject).await?;
        let door = match identity.door_to(request.account, standing) {
            Ok(door) => door,
            Err(refused) => return Ok(Err(refused)),
        };

        // An Apple sign-in that was left waiting ends on this door, which gets the token only its ticket has.
        let now = self.workbench.clock.now();
        let waiting = match identity.provider {
            Provider::Apple => database.apple_tickets().find_unspent(&identity.subject).await?,
            Provider::Google => AppleTickets::new(vec![]),
        };
        let mut batch = Batch::new();
        batch.save_door(door.or_refresh_tokens(waiting.newest_refresh_tokens(now)));
        for spent in waiting.spent(now) {
            batch.save_ticket(spent);
        }

        database.commit(&batch, now).await?;
        Ok(Ok(()))
    }
}
