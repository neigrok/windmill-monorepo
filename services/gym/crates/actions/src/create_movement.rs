use std::collections::BTreeSet;

use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use binding::receipts::{Receipt, ReceiptKind};
use product_gym::commands::create_movement::CreateMovement;
use product_gym::errors::{RecordRef, Refusal};
use product_gym::movement::Movement;

// Adds a movement of the person's own beside the seeds. Sent again, it answers with the movement as it now stands.
pub struct CreateMovementAction(CreateMovement);

impl CreateMovementAction {
    pub fn new(create: CreateMovement) -> Self {
        Self(create)
    }
}

impl WriteAction for CreateMovementAction {
    type Answer = Movement;

    const NAME: &'static str = "create_movement";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<Movement>, Undecided> {
        let id = self.0.id();
        let held = account.find_named(id.as_str()).await?;

        let sent = Receipt::movement(&self.0);
        if let Some(first) = account.find_receipt(ReceiptKind::Movement, id.as_str()).await? {
            let named = RecordRef::Movement(id.clone());
            if !first.answers(&sent) {
                return Err(Refusal::IdTaken(named).into());
            }

            let movements = account.find_movements(&BTreeSet::from([id])).await?;
            let Some(movement) = movements.find(id) else {
                return Err(Refusal::RecordDead(named).into());
            };
            return Ok(Decided::new(movement, Written::Nothing));
        }

        let created = self.0.run(&held, account.seeds())?;

        account.add_receipt(sent).await?;
        let movement = Movement::own(&created, None);
        let written = Written::Records(vec![DoorWrite::Movement(created)]);
        Ok(Decided::new(movement, written))
    }
}
