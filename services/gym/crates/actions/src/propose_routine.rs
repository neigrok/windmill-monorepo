use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use domain::commands::propose_routine::ProposeRoutine;
use domain::intent::Creation;
use domain::plan::PlanEntry;
use domain::proposal::RoutineProposal;

// Puts a change to a routine, or its removal, in front of the person to apply.
pub struct ProposeRoutineAction(ProposeRoutine);

impl ProposeRoutineAction {
    pub fn new(propose: ProposeRoutine) -> Self {
        Self(propose)
    }
}

impl WriteAction for ProposeRoutineAction {
    type Answer = ();

    const NAME: &'static str = "propose_routine";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<()>, Undecided> {
        let propose = &self.0;
        let held = account.find_named(propose.id().as_str()).await?;
        let routine = account.find_named(propose.routine().as_str()).await?;
        let proposals: Vec<RoutineProposal> = account.find_all().await?;
        let planned = propose.ask().entries().iter().map(PlanEntry::movement).collect();
        let now = account.now();
        let movements = account.find_movements(&planned).await?;

        let rivals: Vec<&RoutineProposal> = proposals
            .iter()
            .filter(|rival| rival.routine() == propose.routine() && rival.proposal().is_pending())
            .collect();
        let written = match propose.run(&held, &routine, &movements, &rivals, now)? {
            Creation::New(proposal) => Written::Records(vec![DoorWrite::RoutineProposal(proposal)]),
            Creation::Standing => Written::Nothing,
        };
        Ok(Decided::new((), written))
    }
}
