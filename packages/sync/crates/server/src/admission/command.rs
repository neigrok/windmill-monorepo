use sync_core::declarations::commands::EngineCommand;
use sync_core::declarations::registry::Registry;
use sync_core::id::CommandId;

use crate::errors::RuleError;
use crate::ports::product::{CommandCall, CommandOutcome, Commands, Declared, Locked, Replay};
use crate::refusal::{Refusal, RefusalCode};

// Who answers an intent's command: the product, or the engine, which alone runs a capture (§6.4) and a
// restore. An inverse (K-3) is the product's to declare, and its run waits behind the engine's evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    Product,
    Capture,
    Restore,
    Inverse,
}

impl Runner {
    pub fn new(registry: &Registry, command: CommandId) -> Self {
        let declared = registry.command(command);
        match declared.engine() {
            Some(EngineCommand::Capture) => Self::Capture,
            Some(EngineCommand::Restore) => Self::Restore,
            None if declared.inverse() => Self::Inverse,
            None => Self::Product,
        }
    }
}

// The commands an intent may call, each question of one answered by its runner.
pub struct IntentCommands<'b, C> {
    registry: &'b Registry,
    product: &'b C,
}

impl<'b, C> IntentCommands<'b, C> {
    pub fn new(registry: &'b Registry, product: &'b C) -> Self {
        Self { registry, product }
    }

    // Step 7: the answer of a call that replays one already answered, which skips the intent's guards.
    pub async fn find_replay<T, L>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Option<Replay>, RuleError>
    where
        C: Commands<T>,
        L: Locked<T>,
    {
        match Runner::new(self.registry, call.command()) {
            Runner::Product | Runner::Inverse => self.product.find_replay(call, locked).await,
            Runner::Capture | Runner::Restore => Ok(None),
        }
    }

    // Step 8: the scopes beyond the intent's own that the command writes.
    pub async fn declare<T, L>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        C: Commands<T>,
        L: Locked<T>,
    {
        match Runner::new(self.registry, call.command()) {
            Runner::Product | Runner::Inverse => self.product.declare(call, locked).await,
            Runner::Capture | Runner::Restore => Ok(Declared::default()),
        }
    }

    // Step 8: a first call's run. A capture adds nothing to the intent's own deltas and answers write `[]`.
    pub async fn run<T, L>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError>
    where
        C: Commands<T>,
        L: Locked<T>,
    {
        match Runner::new(self.registry, call.command()) {
            Runner::Product => self.product.run(call, locked).await,
            Runner::Capture => Ok(CommandOutcome::resolved(None)),
            Runner::Restore | Runner::Inverse => Err(Refusal::new(RefusalCode::Internal).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::Json;

    use super::*;

    #[test]
    fn the_engine_runs_captures_and_restores_itself_and_an_inverse_behind_its_evidence() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();

        let called = [
            "probe.branch",
            "probe.captureTree",
            "probe.restore",
            "probe.unbranch",
        ];
        let runners = called.map(|name| Runner::new(&registry, registry.command_id(name).unwrap()));

        assert_eq!(
            runners,
            [
                Runner::Product,
                Runner::Capture,
                Runner::Restore,
                Runner::Inverse
            ]
        );
    }
}
