use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use domain::commands::log_sets::{LogSets, LoggedBatch, SetOutcome};
use domain::workout::LoggedSet;

// Logs sets into an open workout, each once, all of them or none.
pub struct LogSetsAction(LogSets);

impl LogSetsAction {
    pub fn new(log: LogSets) -> Self {
        Self(log)
    }
}

impl WriteAction for LogSetsAction {
    type Answer = LoggedBatch;

    const NAME: &'static str = "log_sets";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<LoggedBatch>, Undecided> {
        let log = &self.0;
        let now = account.now();
        let workout = account.find_workout(log.workout()).await?;
        let claims = account.find_claims(log.sets()).await?;
        let performed = log.sets().iter().map(LoggedSet::movement).collect();
        let movements = account.find_movements(&performed).await?;

        let logged = log.run(&workout, &claims, &movements, now)?;

        // The number a set lands with is the engine's to give, so its write names none.
        let sent = log.sets().iter().zip(logged.sets());
        let created: Vec<DoorWrite> = sent
            .filter(|(_, outcome)| SetOutcome::is_created(outcome))
            .map(|(set, _)| DoorWrite::Set(set.clone()))
            .collect();
        let written = match created.is_empty() {
            true => Written::Nothing,
            false => Written::Records(created),
        };
        Ok(Decided::new(logged, written))
    }
}
