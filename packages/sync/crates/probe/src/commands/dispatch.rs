use sync_core::declarations::registry::Registry;
use sync_core::digest::RegistryFingerprint;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, Inverses, Undo};
use sync_server::ports::product::{
    CommandCall, CommandOutcome, CommandTable, Commands, Declared, Discovery, Locked, OwnScope,
    ProductCommand, ResolvedPart,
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
        Self::Branch,
        Self::Sprout,
        Self::Adopt,
        Self::Start,
        Self::End,
        Self::Copy,
        Self::Tick,
    ];
    const INVERSE: bool = false;

    fn name(self) -> &'static str {
        match self {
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

// The commands that undo one of the probe's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeInverse {
    Unbranch,
}

impl ProductCommand for ProbeInverse {
    const ALL: &'static [Self] = &[Self::Unbranch];
    const INVERSE: bool = true;

    fn name(self) -> &'static str {
        match self {
            Self::Unbranch => "probe.unbranch",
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
        })
    }

    // Admission hands a product only the product's own commands.
    pub fn command(&self, call: &CommandCall<'_>) -> ProbeCommand {
        let Some(command) = self.table.command(call.command()) else {
            unreachable!(
                "admission runs the engine's own commands itself, and asks an inverse as one"
            );
        };
        command
    }
}

impl ResolvedPart for ProbeCommands {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.table.registry_fingerprint())
    }
}

impl<T: ProbeTables> Commands<T> for ProbeCommands {
    // A replay's answer as the intent's own scope gives it, which `probe.sprout` completes in its step's tree.
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        match self.command(call) {
            ProbeCommand::Start => self.start.find_replay(call, own).await,
            ProbeCommand::End => self.end.find_replay(call, own).await,
            ProbeCommand::Tick => self.tick.find_replay(call, own).await,
            ProbeCommand::Copy => self.copy.find_replay(call, own).await,
            ProbeCommand::Branch => self.branch.find_replay(call, own).await,
            ProbeCommand::Sprout => self.sprout.find_replay(call, own).await,
            ProbeCommand::Adopt => self.adopt.find_replay(call, own).await,
        }
    }

    async fn declare<D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        match self.command(call) {
            ProbeCommand::Start => self.start.declare(call, discovery).await,
            ProbeCommand::End => self.end.declare(call, discovery).await,
            ProbeCommand::Tick => self.tick.declare(call, discovery).await,
            ProbeCommand::Copy => self.copy.declare(call, discovery).await,
            ProbeCommand::Branch => self.branch.declare(call, discovery).await,
            ProbeCommand::Sprout => self.sprout.declare(call, discovery).await,
            ProbeCommand::Adopt => self.adopt.declare(call, discovery).await,
        }
    }

    async fn replay<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        replay: CommandOutcome,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        match self.command(call) {
            ProbeCommand::Start => self.start.replay(call, replay, locked).await,
            ProbeCommand::End => self.end.replay(call, replay, locked).await,
            ProbeCommand::Tick => self.tick.replay(call, replay, locked).await,
            ProbeCommand::Copy => self.copy.replay(call, replay, locked).await,
            ProbeCommand::Branch => self.branch.replay(call, replay, locked).await,
            ProbeCommand::Sprout => self.sprout.replay(call, replay, locked).await,
            ProbeCommand::Adopt => self.adopt.replay(call, replay, locked).await,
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
        }
    }
}

// The probe's inverses bound to its registry, beside its commands.
pub struct ProbeInverses {
    table: CommandTable<ProbeInverse>,
    unbranch: UnbranchBoard,
}

impl ProbeInverses {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        Ok(Self {
            table: CommandTable::new(registry).map_err(ProbeError::Binding)?,
            unbranch: UnbranchBoard::new(registry)?,
        })
    }

    pub fn inverse(&self, call: &InverseCall<'_>) -> ProbeInverse {
        let Some(inverse) = self.table.command(call.command()) else {
            unreachable!("admission asks no other command as an inverse");
        };
        inverse
    }
}

impl ResolvedPart for ProbeInverses {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.table.registry_fingerprint())
    }
}

impl<T: ProbeTables> Inverses<T> for ProbeInverses {
    async fn declare<D: Discovery<T>>(
        &self,
        call: &InverseCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        match self.inverse(call) {
            ProbeInverse::Unbranch => self.unbranch.declare(call, discovery).await,
        }
    }

    fn proves(&self, call: &InverseCall<'_>) -> bool {
        match self.inverse(call) {
            ProbeInverse::Unbranch => Inverses::<T>::proves(&self.unbranch, call),
        }
    }

    async fn undo<L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        match self.inverse(call) {
            ProbeInverse::Unbranch => self.unbranch.undo(call, locked).await,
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
        const INVERSE: bool = false;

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
            Self::Probe(ProbeCommand::Branch),
            Self::Probe(ProbeCommand::Sprout),
            Self::Probe(ProbeCommand::Adopt),
            Self::Probe(ProbeCommand::Start),
            Self::Probe(ProbeCommand::End),
            Self::Probe(ProbeCommand::Copy),
            Self::Probe(ProbeCommand::Tick),
            Self::Fly,
        ];
        const INVERSE: bool = false;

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
        let commands = CommandTable::<ProbeCommand>::new(registry).unwrap();
        let inverses = CommandTable::<ProbeInverse>::new(registry).unwrap();

        let resolved: Vec<String> = registry
            .commands()
            .iter()
            .map(|declared| {
                let command = commands.command(declared.id());
                match (command, inverses.command(declared.id())) {
                    (Some(command), None) => format!("{} runs {command:?}", declared.name()),
                    (None, Some(inverse)) => format!("{} undoes as {inverse:?}", declared.name()),
                    (None, None) => format!("{} runs in the engine", declared.name()),
                    (Some(_), Some(_)) => unreachable!("a command is an inverse or it is not"),
                }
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
                "probe.unbranch undoes as Unbranch",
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
