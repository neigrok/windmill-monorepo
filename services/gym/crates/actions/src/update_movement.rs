use std::collections::BTreeSet;

use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use binding::receipts::{Receipt, ReceiptKind};
use product_gym::commands::update_movement::UpdateMovement;
use product_gym::errors::Refusal;
use product_gym::movement::Movement;

// Changes what a movement is called or loaded with, once for each request id, and answers with it as it stands.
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
    type Answer = Movement;

    const NAME: &'static str = "update_movement";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<Movement>, Undecided> {
        let update = &self.update;
        let id = update.movement();

        let sent = self.request.as_ref().map(|request| Receipt::movement_edit(request, update));
        let first = match &self.request {
            Some(request) => account.find_receipt(ReceiptKind::MovementEdit, request).await?,
            None => None,
        };
        let is_repeat = first.is_some();
        if first.is_some_and(|first| !sent.as_ref().is_some_and(|sent| first.answers(sent))) {
            return Err(Refusal::EditRepeatDiffers(id.clone()).into());
        }

        let movements = account.find_movements(&BTreeSet::from([id])).await?;
        if is_repeat {
            let Some(movement) = movements.find(id) else {
                return Err(Refusal::UnknownMovement(id.clone()).into());
            };
            return Ok(Decided::new(movement, Written::Nothing));
        }

        let edit = update.run(&movements)?;

        if let Some(sent) = sent {
            account.add_receipt(sent).await?;
        }
        let movement = edit.movement().clone();
        let written = Written::Records(vec![DoorWrite::MovementEdit(edit)]);
        Ok(Decided::new(movement, written))
    }
}
