use std::sync::Arc;

use domain::changes::Changes;
use sync_core::digest::RegistryFingerprint;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, CommandTable, Commands, Declared, Discovery, Locked, OwnScope,
    ProductCommand, ResolvedPart,
};

use crate::commands::apply_proposal::ApplyProposal;
use crate::commands::apply_workout_proposal::ApplyWorkoutProposal;
use crate::commands::close_stale::CloseStale;
use crate::commands::correct_session::CorrectSession;
use crate::commands::desk::CommandDesk;
use crate::commands::dismiss_proposal::DismissProposal;
use crate::commands::dismiss_workout_proposal::DismissWorkoutProposal;
use crate::commands::finish::FinishSession;
use crate::commands::import_session::ImportSession;
use crate::commands::start::Start;
use crate::errors::BindError;
use crate::log_tables::WorkoutTable;
use crate::receipts::{Receipt, ReceiptTable};

// Gym's commands, as the registry names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GymCommand {
    Start,
    CloseStale,
    Finish,
    ImportSession,
    CorrectSession,
    ApplyProposal,
    DismissProposal,
    ApplyWorkoutProposal,
    DismissWorkoutProposal,
}

impl ProductCommand for GymCommand {
    const ALL: &'static [Self] = &[
        Self::Start,
        Self::CloseStale,
        Self::Finish,
        Self::ImportSession,
        Self::CorrectSession,
        Self::ApplyProposal,
        Self::DismissProposal,
        Self::ApplyWorkoutProposal,
        Self::DismissWorkoutProposal,
    ];
    const INVERSE: bool = false;

    fn name(self) -> &'static str {
        match self {
            Self::Start => "gym.start",
            Self::CloseStale => "gym.closeStale",
            Self::Finish => "gym.finish",
            Self::ImportSession => "gym.importSession",
            Self::CorrectSession => "gym.correctSession",
            Self::ApplyProposal => "gym.applyProposal",
            Self::DismissProposal => "gym.dismissProposal",
            Self::ApplyWorkoutProposal => "gym.applyWorkoutProposal",
            Self::DismissWorkoutProposal => "gym.dismissWorkoutProposal",
        }
    }
}

pub struct GymCommands<W, C> {
    table: CommandTable<GymCommand>,
    desk: Arc<CommandDesk<W, C>>,
    start: Start<W, C>,
    close_stale: CloseStale<W, C>,
    finish: FinishSession<W, C>,
    import_session: ImportSession<W, C>,
    correct_session: CorrectSession<W, C>,
    apply_proposal: ApplyProposal<W, C>,
    dismiss_proposal: DismissProposal<W, C>,
    apply_workout_proposal: ApplyWorkoutProposal<W, C>,
    dismiss_workout_proposal: DismissWorkoutProposal<W, C>,
}

impl<W, C> GymCommands<W, C> {
    pub fn new(desk: CommandDesk<W, C>) -> Result<Self, BindError> {
        let table = CommandTable::new(desk.declarations().registry())?;

        let desk = Arc::new(desk);
        Ok(Self {
            table,
            start: Start::new(Arc::clone(&desk)),
            close_stale: CloseStale::new(Arc::clone(&desk)),
            finish: FinishSession::new(Arc::clone(&desk)),
            import_session: ImportSession::new(Arc::clone(&desk)),
            correct_session: CorrectSession::new(Arc::clone(&desk)),
            apply_proposal: ApplyProposal::new(Arc::clone(&desk)),
            dismiss_proposal: DismissProposal::new(Arc::clone(&desk)),
            apply_workout_proposal: ApplyWorkoutProposal::new(Arc::clone(&desk)),
            dismiss_workout_proposal: DismissWorkoutProposal::new(Arc::clone(&desk)),
            desk,
        })
    }

    // Admission hands a product only the product's own commands.
    pub fn command(&self, call: &CommandCall<'_>) -> GymCommand {
        let Some(command) = self.table.command(call.command()) else {
            unreachable!("the engine runs its own commands itself, and gym declares no inverse");
        };
        command
    }
}

impl<W, C> ResolvedPart for GymCommands<W, C> {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.desk.declarations().registry_fingerprint())
    }
}

impl<T, W, C> Commands<T> for GymCommands<W, C>
where
    T: Send,
    W: WorkoutTable<T>,
    C: ReceiptTable<T>,
{
    // The receipt the first call left, by which a repeat is answered past its guards.
    type Replay = Receipt;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<Receipt>, RuleError> {
        match self.command(call) {
            GymCommand::Start => self.start.find_receipt(call, own).await,
            GymCommand::ImportSession => self.import_session.find_receipt(call, own).await,
            GymCommand::CorrectSession => self.correct_session.find_receipt(call, own).await,
            GymCommand::ApplyProposal => self.apply_proposal.find_receipt(call, own).await,
            GymCommand::ApplyWorkoutProposal => {
                self.apply_workout_proposal.find_receipt(call, own).await
            }
            GymCommand::CloseStale
            | GymCommand::Finish
            | GymCommand::DismissProposal
            | GymCommand::DismissWorkoutProposal => Ok(None),
        }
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
        call: &CommandCall<'_>,
        receipt: Receipt,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        match self.command(call) {
            GymCommand::Start => self.start.run(call, Some(receipt), locked).await,
            GymCommand::ImportSession => self.import_session.replay(call, receipt, locked).await,
            GymCommand::CorrectSession => self.correct_session.replay(call, receipt, locked).await,
            GymCommand::ApplyProposal | GymCommand::ApplyWorkoutProposal => {
                let rows = self.desk.rows(call);
                Ok(self.desk.answer(call, &Changes::default(), &rows))
            }
            GymCommand::CloseStale
            | GymCommand::Finish
            | GymCommand::DismissProposal
            | GymCommand::DismissWorkoutProposal => {
                unreachable!("a command that keeps no receipt finds none to answer by")
            }
        }
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        match self.command(call) {
            GymCommand::Start => self.start.run(call, None, locked).await,
            GymCommand::CloseStale => self.close_stale.run(call, locked).await,
            GymCommand::Finish => self.finish.run(call, locked).await,
            GymCommand::ImportSession => self.import_session.run(call, locked).await,
            GymCommand::CorrectSession => self.correct_session.run(call, locked).await,
            GymCommand::ApplyProposal => self.apply_proposal.run(call, locked).await,
            GymCommand::DismissProposal => self.dismiss_proposal.run(call, locked).await,
            GymCommand::ApplyWorkoutProposal => self.apply_workout_proposal.run(call, locked).await,
            GymCommand::DismissWorkoutProposal => {
                self.dismiss_workout_proposal.run(call, locked).await
            }
        }
    }
}
