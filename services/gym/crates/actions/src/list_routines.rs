use binding::door::read_account::ReadAccount;
use product_gym::errors::{RecordRef, Refusal};
use product_gym::ids::RoutineId;
use product_gym::reads::program::ProgramDay;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// The program, or one day of it.
pub struct ListRoutinesAction {
    routine: Option<RoutineId>,
}

impl ListRoutinesAction {
    pub fn new(routine: Option<RoutineId>) -> Self {
        Self { routine }
    }
}

impl ReadAction for ListRoutinesAction {
    type Answer = Vec<ProgramDay>;

    fn closes_stale(&self) -> bool {
        false
    }

    fn reads_whole_log(&self) -> bool {
        false
    }

    async fn read<A: ReadAccount>(&self, account: &mut A) -> Result<Vec<ProgramDay>, ReadFailure> {
        let routines = account.find_all().await?;
        let workouts = account.find_all().await?;
        let proposals = account.find_all().await?;

        let days = ProgramDay::all(routines, &workouts, &proposals);
        let Some(routine) = &self.routine else {
            return Ok(days);
        };
        match days.into_iter().find(|day| day.id() == routine) {
            Some(day) => Ok(vec![day]),
            None => Err(Refusal::UnknownRecord(RecordRef::Routine(routine.clone())).into()),
        }
    }
}
