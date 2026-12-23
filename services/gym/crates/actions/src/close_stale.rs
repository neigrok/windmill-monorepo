use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorCommand;

// Closes the workouts nothing was logged into for so long that they are over.
pub struct CloseStaleAction;

impl WriteAction for CloseStaleAction {
    type Answer = ();

    const NAME: &'static str = "close_stale";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<()>, Undecided> {
        let now = account.now();
        let open = account.find_open_workouts().await?;

        let written = match open.iter().any(|workout| workout.is_stale(now)) {
            true => Written::Command(DoorCommand::CloseStale),
            false => Written::Nothing,
        };
        Ok(Decided::new((), written))
    }
}
