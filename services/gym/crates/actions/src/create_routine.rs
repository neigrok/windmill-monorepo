use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use binding::receipts::{Receipt, ReceiptKind};
use product_gym::commands::create_routine::CreateRoutine;
use product_gym::errors::{RecordRef, Refusal};
use product_gym::intent::Named;
use product_gym::plan::PlanEntry;
use product_gym::routine::Routine;

// Adds a day to the program. Sent again, it answers with the day as it now stands.
pub struct CreateRoutineAction(CreateRoutine);

impl CreateRoutineAction {
    pub fn new(create: CreateRoutine) -> Self {
        Self(create)
    }
}

impl WriteAction for CreateRoutineAction {
    type Answer = Routine;

    const NAME: &'static str = "create_routine";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<Routine>, Undecided> {
        let routine = self.0.routine();
        let id = routine.id().as_str();
        let held: Named<Routine> = account.find_named(id).await?;

        let sent = Receipt::routine(&self.0);
        if let Some(first) = account.find_receipt(ReceiptKind::Routine, id).await? {
            let named = RecordRef::Routine(routine.id().clone());
            if !first.answers(&sent) {
                return Err(Refusal::IdTaken(named).into());
            }
            return Ok(Decided::new(
                held.standing(named)?.clone(),
                Written::Nothing,
            ));
        }

        let planned = routine.entries().iter().map(PlanEntry::movement).collect();
        let movements = account.find_movements(&planned).await?;
        let created = self.0.run(&held, &movements)?;

        account.add_receipt(sent).await?;
        let written = Written::Records(vec![DoorWrite::Routine(created.clone())]);
        Ok(Decided::new(created, written))
    }
}
