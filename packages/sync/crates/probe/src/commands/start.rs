use std::slice;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_core::record::LifeState;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandDelta, CommandOutcome, Commands, Declared, Discovery, Effects, Locked,
    OwnScope, ServerDelta, WriteEntry, WriteStamp,
};
use sync_server::ports::store::Stored;

use crate::commands::arguments::Arguments;
use crate::errors::ProbeError;
use crate::fields::ProbeField;
use crate::tables::{ProbeTables, ProbeWrite};

// `probe.start`: a scope keeps one open run. A receipt, the called id to the run it resolved to,
// answers a replay; a start beside an open run joins it, or is refused.
pub struct StartRun {
    started_at: ProbeField,
    label: ProbeField,
}

impl StartRun {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        Ok(Self {
            started_at: ProbeField::new(registry, "run", "startedAt")?,
            label: ProbeField::new(registry, "run", "label")?,
        })
    }
}

impl<T: ProbeTables> Commands<T> for StartRun {
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        let called = Arguments::new(call.args()).text("id")?;
        let scope = own.own_scope();

        let Some(resolved) = own.storage().find_receipt(scope.key(), called).await? else {
            return Ok(None);
        };
        let run_type = self.started_at.type_decl().id();
        let resolved = RecordId::named(&resolved);
        let stored = own.find_stored(&scope, run_type, slice::from_ref(&resolved)).await?;

        let run = stored.iter().find_map(Stored::alive_row);
        let write = run.map(|run| WriteEntry::resolved(run, &RecordId::named(called)));
        Ok(Some(CommandOutcome::resolved(write)))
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
        let called = args.text("id")?;
        let called_id = RecordId::named(called);
        let scope = locked.own_scope();
        let run_type = self.started_at.type_decl();

        if let Some(open) = locked.storage().find_open_run(scope.key()).await? {
            if args.value("join") != Some(&Json::Bool(true)) {
                return Err(Arguments::invalid().into());
            }
            let Json::String(resolved) = open.to_json() else {
                unreachable!("a run's id is the string its pattern admits");
            };
            let receipt = ProbeWrite::Receipt {
                scope: scope.key().clone(),
                called: called.into(),
                resolved,
            };
            locked.storage().write(&[receipt]).await?;

            let stored = locked.find_stored(&scope, run_type.id(), slice::from_ref(&open)).await?;
            let run = stored.iter().find_map(Stored::alive_row);
            let write = run.map(|run| WriteEntry::resolved(run, &called_id).with_from(called_id));
            return Ok(CommandOutcome::resolved(write));
        }

        let minted = WriteStamp::Minted;
        let started_at = Json::Number(Number::count(args.time("startedAt")?.get()));
        let mut run = ServerDelta::new(Arc::clone(run_type), called_id.clone())
            .with_born(minted)
            .with_life(LifeState::Alive, minted)
            .with_register(self.started_at.decl(), started_at, minted)?;
        let mut written = WriteEntry::new(Arc::clone(run_type), called_id)
            .with_born(minted)
            .with_field(self.started_at.decl(), minted)?;
        if let Some(label) = args.value("label") {
            run = run.with_register(self.label.decl(), label.clone(), minted)?;
            written = written.with_field(self.label.decl(), minted)?;
        }

        let receipt = ProbeWrite::Receipt {
            scope: scope.key().clone(),
            called: called.into(),
            resolved: called.into(),
        };
        locked.storage().write(&[receipt]).await?;

        let mut effects = Effects::new();
        effects.push(scope.key().clone(), CommandDelta::new(run));
        Ok(CommandOutcome::new(effects, vec![written], None))
    }
}
