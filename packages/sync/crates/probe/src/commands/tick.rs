use std::sync::Arc;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandDelta, CommandOutcome, Commands, Declared, Discovery, Effects, Locked,
    OwnScope, ServerDelta, WriteStamp,
};
use sync_server::ports::store::Stored;

use crate::errors::ProbeError;
use crate::fields::ProbeField;
use crate::tables::ProbeTables;

// `probe.tick`, the server's own command: ends now every open run that started `AFTER` ago or more.
pub struct TickRuns {
    ended_at: ProbeField,
}

impl TickRuns {
    pub const AFTER: Duration = Duration::from_mins(10);

    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        Ok(Self {
            ended_at: ProbeField::new(registry, "run", "endedAt")?,
        })
    }

    // The latest start a run ended now has, none while the clock has not run that long.
    pub fn started_by(server_now: EpochMs) -> Option<EpochMs> {
        let after = u64::try_from(Self::AFTER.as_millis()).ok()?;
        server_now.get().checked_sub(after).and_then(EpochMs::new)
    }
}

impl<T: ProbeTables> Commands<T> for TickRuns {
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        _own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        replay: CommandOutcome,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        Ok(replay)
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let scope = locked.own_scope();
        let server_now = call.intent().server_now();
        let run_type = self.ended_at.type_decl();

        let overdue = match Self::started_by(server_now) {
            Some(started_by) => {
                locked.storage().find_runs_started_by(scope.key(), started_by).await?
            }
            None => Vec::new(),
        };
        if overdue.is_empty() {
            return Ok(CommandOutcome::resolved(None));
        }
        let stored = locked.find_stored(&scope, run_type.id(), &overdue).await?;

        let mut effects = Effects::new();
        for run in stored.iter().filter_map(Stored::alive_row) {
            let ended_at = Json::Number(Number::count(server_now.get()));
            let end = ServerDelta::new(Arc::clone(run_type), run.id().clone());
            let end = match run.record().lattices().born() {
                Some(born) => end.with_born(WriteStamp::Carried(born.stamp())),
                None => end,
            };
            let end = end.with_register(self.ended_at.decl(), ended_at, WriteStamp::Minted)?;
            effects.push(scope.key().clone(), CommandDelta::new(end));
        }
        Ok(CommandOutcome::new(effects, Vec::new(), None))
    }
}
