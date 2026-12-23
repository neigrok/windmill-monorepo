use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use domain::commands::create_movement::CreateMovement;
use domain::intent::Creation;

// Adds a movement of the person's own beside the seeds.
pub struct CreateMovementAction(CreateMovement);

impl CreateMovementAction {
    pub fn new(create: CreateMovement) -> Self {
        Self(create)
    }
}

impl WriteAction for CreateMovementAction {
    type Answer = ();

    const NAME: &'static str = "create_movement";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<()>, Undecided> {
        let held = account.find_named(self.0.id().as_str()).await?;

        let written = match self.0.run(&held, account.seeds())? {
            Creation::New(movement) => Written::Records(vec![DoorWrite::Movement(movement)]),
            Creation::Standing => Written::Nothing,
        };
        Ok(Decided::new((), written))
    }
}
