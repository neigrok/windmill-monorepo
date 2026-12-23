use std::collections::BTreeSet;

use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use binding::receipts::{Receipt, ReceiptKind};
use domain::commands::update_movement::UpdateMovement;
use domain::errors::Refusal;

// Changes what a movement is called or loaded with, once for each request id.
pub struct UpdateMovementAction {
    update: UpdateMovement,
    request: Option<String>,
}

impl UpdateMovementAction {
    pub fn new(update: UpdateMovement, request: Option<String>) -> Self {
        Self { update, request }
    }
}

impl WriteAction for UpdateMovementAction {
    type Answer = ();

    const NAME: &'static str = "update_movement";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<()>, Undecided> {
        let update = &self.update;
        let movement = update.movement();

        if let Some(request) = &self.request {
            let receipt = account.find_receipt(ReceiptKind::Movement, request).await?;
            match receipt {
                Some(receipt) if receipt.answers_update(update) => {
                    return Ok(Decided::new((), Written::Nothing));
                }
                Some(_) => return Err(Refusal::EditRepeatDiffers(movement.clone()).into()),
                None => {}
            }
        }

        let movements = account.find_movements(&BTreeSet::from([movement])).await?;
        let edit = update.run(&movements)?;

        if let Some(request) = &self.request {
            account.add_receipt(Receipt::movement(request, update)).await?;
        }
        let written = Written::Records(vec![DoorWrite::MovementEdit(edit)]);
        Ok(Decided::new((), written))
    }
}
