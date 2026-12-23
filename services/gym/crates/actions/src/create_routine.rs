use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use domain::commands::create_routine::CreateRoutine;
use domain::intent::Creation;
use domain::plan::PlanEntry;

// Adds a day to the program.
pub struct CreateRoutineAction(CreateRoutine);

impl CreateRoutineAction {
    pub fn new(create: CreateRoutine) -> Self {
        Self(create)
    }
}

impl WriteAction for CreateRoutineAction {
    type Answer = ();

    const NAME: &'static str = "create_routine";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<()>, Undecided> {
        let routine = self.0.routine();
        let held = account.find_named(routine.id().as_str()).await?;
        let planned = routine.entries().iter().map(PlanEntry::movement).collect();
        let movements = account.find_movements(&planned).await?;

        let written = match self.0.run(&held, &movements)? {
            Creation::New(routine) => Written::Records(vec![DoorWrite::Routine(routine)]),
            Creation::Standing => Written::Nothing,
        };
        Ok(Decided::new((), written))
    }
}
