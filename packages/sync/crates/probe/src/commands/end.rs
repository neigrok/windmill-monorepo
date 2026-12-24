use std::slice;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::codes::RefusalCode;
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandDelta, CommandOutcome, Commands, Declared, Discovery, Effects, Locked,
    OwnScope, ServerDelta, WriteEntry, WriteStamp,
};
use sync_server::refusal::Refusal;

use crate::commands::arguments::Arguments;
use crate::errors::ProbeError;
use crate::fields::ProbeField;
use crate::tables::ProbeTables;

// `probe.end`: ends an open run no earlier than it started; a run already ended keeps its end.
pub struct EndRun {
    started_at: ProbeField,
    ended_at: ProbeField,
}

impl EndRun {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        Ok(Self {
            started_at: ProbeField::new(registry, "run", "startedAt")?,
            ended_at: ProbeField::new(registry, "run", "endedAt")?,
        })
    }
}

impl<T: ProbeTables> Commands<T> for EndRun {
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
        let args = Arguments::new(call.args());
        let run_id = args.id("runId")?;
        let ended_at = args.time("endedAt")?;
        let scope = locked.own_scope();
        let run_type = self.ended_at.type_decl();

        let stored = locked.find_stored(&scope, run_type, slice::from_ref(&run_id)).await?;
        let Some(stored) = stored.first() else {
            return Err(Refusal::new(RefusalCode::UnknownRecord).into());
        };
        let Some(run) = stored.alive_row().map(|row| row.record()) else {
            return Err(Refusal::new(RefusalCode::RecordDead).into());
        };

        let started_at = self.started_at.value(run).and_then(EpochMs::parse);
        if started_at.is_some_and(|started_at| ended_at < started_at) {
            return Err(Arguments::invalid().into());
        }
        if self.ended_at.value(run).is_some() {
            return Ok(CommandOutcome::resolved(None));
        }

        let ended_at = Json::Number(Number::count(ended_at.get()));
        let end = ServerDelta::new(Arc::clone(run_type), run_id.clone());
        let end = match run.lattices().born() {
            Some(born) => end.with_born(WriteStamp::Carried(born.stamp())),
            None => end,
        };
        let end = end.with_register(self.ended_at.decl(), ended_at, WriteStamp::Minted)?;
        let written = WriteEntry::new(Arc::clone(run_type), run_id)
            .with_field(self.ended_at.decl(), WriteStamp::Minted)?;

        let mut effects = Effects::new();
        effects.push(scope.key().clone(), CommandDelta::new(end));
        Ok(CommandOutcome::new(effects, vec![written], None))
    }
}
