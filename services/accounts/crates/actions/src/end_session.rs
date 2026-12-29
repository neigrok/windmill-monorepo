use domain::batch::Batch;
use domain::caller::Caller;
use domain::session::SessionId;

use crate::action::{Action, AttemptError, Workbench};

pub struct SessionEnding {
    pub session: SessionId,
    pub caller: Caller,
}

// Ended also where it was over before, so a repeat ends as the first did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndingOutcome {
    Ended,
    CallersOwnEnded,
    NobodySignedIn,
    SomeoneElses,
}

pub struct EndSession {
    workbench: Workbench,
}

impl EndSession {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for EndSession {
    type Input = SessionEnding;
    type Outcome = EndingOutcome;

    async fn attempt(&self, ending: &SessionEnding) -> Result<EndingOutcome, AttemptError> {
        let Workbench {
            database, clock, ..
        } = &self.workbench;
        let Some(session) = database.sessions().find(ending.session).await? else {
            return Ok(EndingOutcome::Ended);
        };

        let now = clock.now();
        let signed_in = ending.caller.signed_in();
        let is_callers =
            signed_in.is_some_and(|signed_in| signed_in.account().id() == session.account());
        if !is_callers && !session.is_live(now) {
            return Ok(EndingOutcome::Ended);
        }
        let Some(signed_in) = signed_in else {
            return Ok(EndingOutcome::NobodySignedIn);
        };
        if !is_callers {
            return Ok(EndingOutcome::SomeoneElses);
        }

        let is_own = session.id() == signed_in.session().id();
        let mut batch = Batch::new();
        batch.end_session(session);
        database.commit(&batch, now).await?;

        if is_own {
            return Ok(EndingOutcome::CallersOwnEnded);
        }
        Ok(EndingOutcome::Ended)
    }
}
