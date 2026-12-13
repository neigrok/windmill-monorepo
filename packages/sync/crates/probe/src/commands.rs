use std::future::{Future, ready};

use sync_core::declarations::registry::Registry;
use sync_server::errors::{BindingError, RuleError};
use sync_server::ports::product::{
    CommandCall, CommandOutcome, CommandTable, Commands, Declared, Locked, ProductCommand,
};

use crate::binding::ProbeBinding;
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

// The probe's commands, resolved against its registry once, pending until admission runs them.
pub struct ProbeCommands {
    table: CommandTable<ProbeCommand>,
}

impl ProbeCommands {
    pub fn new(registry: &Registry) -> Result<Self, BindingError> {
        let table = CommandTable::new(registry)?;
        Ok(Self { table })
    }

    // Admission hands a product only the product's own commands.
    pub fn command(&self, call: &CommandCall<'_>) -> ProbeCommand {
        let Some(command) = self.table.command(call.command()) else {
            unreachable!("admission runs the engine's own commands itself");
        };
        command
    }

    pub fn pending(&self, call: &CommandCall<'_>) -> RuleError {
        match self.command(call) {
            ProbeCommand::Unbranch
            | ProbeCommand::Branch
            | ProbeCommand::Sprout
            | ProbeCommand::Adopt
            | ProbeCommand::Start
            | ProbeCommand::End
            | ProbeCommand::Copy
            | ProbeCommand::Tick => ProbeBinding::pending("commands"),
        }
    }
}

impl<T: ProbeTables> Commands<T> for ProbeCommands {
    fn declare<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> impl Future<Output = Result<Declared, RuleError>> + Send {
        ready(Err(self.pending(call)))
    }

    fn replays<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> impl Future<Output = Result<bool, RuleError>> + Send {
        ready(Err(self.pending(call)))
    }

    fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> impl Future<Output = Result<CommandOutcome, RuleError>> + Send {
        ready(Err(self.pending(call)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
