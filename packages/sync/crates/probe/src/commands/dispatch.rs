use sync_core::declarations::registry::Registry;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, CommandTable, Commands, Declared, Locked, ProductCommand, Replay,
};

use crate::commands::adopt::AdoptTag;
use crate::commands::branch::BranchBoard;
use crate::commands::copy::CopyBoard;
use crate::commands::end::EndRun;
use crate::commands::sprout::SproutBoard;
use crate::commands::start::StartRun;
use crate::commands::tick::TickRuns;
use crate::commands::unbranch::UnbranchBoard;
use crate::errors::ProbeError;
use crate::tables::ProbeTables;

// The probe's own commands; capture and restore are the engine's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeCommand {
    Unbranch,
    Branch,
    Sprout,
    Adopt,
    Start,
    End,
    Copy,
    Tick,
}

impl ProductCommand for ProbeCommand {
    const ALL: &'static [Self] = &[
        Self::Unbranch,
        Self::Branch,
        Self::Sprout,
        Self::Adopt,
        Self::Start,
        Self::End,
        Self::Copy,
        Self::Tick,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Unbranch => "probe.unbranch",
            Self::Branch => "probe.branch",
            Self::Sprout => "probe.sprout",
            Self::Adopt => "probe.adopt",
            Self::Start => "probe.start",
            Self::End => "probe.end",
            Self::Copy => "probe.copy",
            Self::Tick => "probe.tick",
        }
    }
}

// The probe's commands bound to its registry, each answering its own calls.
pub struct ProbeCommands {
    table: CommandTable<ProbeCommand>,
    start: StartRun,
    end: EndRun,
    tick: TickRuns,
    copy: CopyBoard,
    branch: BranchBoard,
    sprout: SproutBoard,
    adopt: AdoptTag,
    unbranch: UnbranchBoard,
}

impl ProbeCommands {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        Ok(Self {
            table: CommandTable::new(registry).map_err(ProbeError::Binding)?,
            start: StartRun::new(registry)?,
            end: EndRun::new(registry)?,
            tick: TickRuns::new(registry)?,
            copy: CopyBoard::new(registry)?,
            branch: BranchBoard::new(registry)?,
            sprout: SproutBoard::new(registry)?,
            adopt: AdoptTag::new(registry)?,
            unbranch: UnbranchBoard::new(),
        })
    }

    // Admission hands a product only the product's own commands.
    pub fn command(&self, call: &CommandCall<'_>) -> ProbeCommand {
        let Some(command) = self.table.command(call.command()) else {
            unreachable!("admission runs the engine's own commands itself");
        };
        command
    }
}

impl<T: ProbeTables> Commands<T> for ProbeCommands {
    async fn find_replay<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Option<Replay>, RuleError> {
        match self.command(call) {
            ProbeCommand::Start => self.start.find_replay(call, locked).await,
            ProbeCommand::End => self.end.find_replay(call, locked).await,
            ProbeCommand::Tick => self.tick.find_replay(call, locked).await,
            ProbeCommand::Copy => self.copy.find_replay(call, locked).await,
            ProbeCommand::Branch => self.branch.find_replay(call, locked).await,
            ProbeCommand::Sprout => self.sprout.find_replay(call, locked).await,
            ProbeCommand::Adopt => self.adopt.find_replay(call, locked).await,
            ProbeCommand::Unbranch => self.unbranch.find_replay(call, locked).await,
        }
    }

    async fn declare<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError> {
        match self.command(call) {
            ProbeCommand::Start => self.start.declare(call, locked).await,
            ProbeCommand::End => self.end.declare(call, locked).await,
            ProbeCommand::Tick => self.tick.declare(call, locked).await,
            ProbeCommand::Copy => self.copy.declare(call, locked).await,
            ProbeCommand::Branch => self.branch.declare(call, locked).await,
            ProbeCommand::Sprout => self.sprout.declare(call, locked).await,
            ProbeCommand::Adopt => self.adopt.declare(call, locked).await,
            ProbeCommand::Unbranch => self.unbranch.declare(call, locked).await,
        }
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        match self.command(call) {
            ProbeCommand::Start => self.start.run(call, locked).await,
            ProbeCommand::End => self.end.run(call, locked).await,
            ProbeCommand::Tick => self.tick.run(call, locked).await,
            ProbeCommand::Copy => self.copy.run(call, locked).await,
            ProbeCommand::Branch => self.branch.run(call, locked).await,
            ProbeCommand::Sprout => self.sprout.run(call, locked).await,
            ProbeCommand::Adopt => self.adopt.run(call, locked).await,
            ProbeCommand::Unbranch => self.unbranch.run(call, locked).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_server::errors::BindingError;

    use super::*;
    use crate::binding::ProbeBinding;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum StartOnly {
        Start,
    }

    impl ProductCommand for StartOnly {
        const ALL: &'static [Self] = &[Self::Start];

        fn name(self) -> &'static str {
            match self {
                Self::Start => "probe.start",
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum OneTooMany {
        Probe(ProbeCommand),
        Fly,
    }

    impl ProductCommand for OneTooMany {
        const ALL: &'static [Self] = &[
            Self::Probe(ProbeCommand::Unbranch),
            Self::Probe(ProbeCommand::Branch),
            Self::Probe(ProbeCommand::Sprout),
            Self::Probe(ProbeCommand::Adopt),
            Self::Probe(ProbeCommand::Start),
            Self::Probe(ProbeCommand::End),
            Self::Probe(ProbeCommand::Copy),
            Self::Probe(ProbeCommand::Tick),
            Self::Fly,
        ];

        fn name(self) -> &'static str {
            match self {
                Self::Probe(command) => command.name(),
                Self::Fly => "probe.fly",
            }
        }
    }

    #[test]
    fn the_registry_resolves_each_of_the_probes_commands_and_none_of_the_engines() {
        let binding = ProbeBinding::new().unwrap();
        let registry = binding.registry();
        let table = CommandTable::<ProbeCommand>::new(registry).unwrap();

        let resolved: Vec<String> = registry
            .commands()
            .iter()
            .map(|declared| match table.command(declared.id()) {
                Some(command) => format!("{} runs {command:?}", declared.name()),
                None => format!("{} runs in the engine", declared.name()),
            })
            .collect();

        assert_eq!(
            resolved,
            [
                "probe.adopt runs Adopt",
                "probe.branch runs Branch",
                "probe.capture runs in the engine",
                "probe.captureOverlay runs in the engine",
                "probe.captureTree runs in the engine",
                "probe.copy runs Copy",
                "probe.end runs End",
                "probe.restore runs in the engine",
                "probe.restoreOverlay runs in the engine",
                "probe.restoreTree runs in the engine",
                "probe.sprout runs Sprout",
                "probe.start runs Start",
                "probe.tick runs Tick",
                "probe.unbranch runs Unbranch",
            ]
        );
    }

    #[test]
    fn a_product_that_leaves_a_registry_command_unbound_does_not_bind() {
        let binding = ProbeBinding::new().unwrap();

        let refused = CommandTable::<StartOnly>::new(binding.registry()).err();

        assert_eq!(
            refused,
            Some(BindingError::UnboundCommand("probe.adopt".into()))
        );
    }

    #[test]
    fn a_product_command_the_registry_does_not_declare_does_not_bind() {
        let binding = ProbeBinding::new().unwrap();

        let refused = CommandTable::<OneTooMany>::new(binding.registry()).err();

        assert_eq!(
            refused,
            Some(BindingError::UndeclaredCommand("probe.fly".into()))
        );
    }
}
