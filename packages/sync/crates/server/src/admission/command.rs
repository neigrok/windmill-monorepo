use crate::admission::evidence::Proof;
use crate::admission::restore;
use crate::admission::restore_shape::Restore;
use crate::admission::result::{InverseDetail, OperationOutcome};
use crate::admission::shape::CommandArguments;
use crate::admission::working::Working;
use crate::errors::RuleError;
use crate::ports::inverse::{InverseCall, Inverses, Undo};
use crate::ports::product::{
    CommandCall, CommandOutcome, Commands, Declared, Discovery, Effects, IntentView, Locked,
    OwnScope,
};
use crate::ports::store::Epoch;
use crate::refusal::{Refusal, RefusalCode};

// An intent's command as admission asks it, each question answered by its runner: the product, or the
// engine, which alone runs a capture and a restore, and asks an inverse only while its evidence holds.
pub enum IntentCall<'w> {
    Product(CommandCall<'w>),
    Capture,
    Restore(&'w Restore),
    Inverse(InverseCall<'w>),
}

impl<'w> IntentCall<'w> {
    // The intent's command beside the view it was called in, none where it calls none.
    pub fn new(working: &'w Working, view: IntentView<'w>) -> Option<Self> {
        let command = working.intent().command()?;
        let call = match command.arguments() {
            CommandArguments::Product { sent, clamped } => {
                let args = clamped.as_ref().unwrap_or(sent);
                Self::Product(CommandCall::new(view, command.id(), args, sent))
            }
            CommandArguments::Capture => Self::Capture,
            CommandArguments::Restore(restore) => Self::Restore(restore),
            CommandArguments::Inverse { args, evidence } => {
                Self::Inverse(InverseCall::new(view, command.id(), args, evidence))
            }
        };
        Some(call)
    }

    // Step 7: the replay a call makes of one already answered, which skips the intent's guards. Only a command
    // of the product's has a replay rule.
    pub async fn find_replay<T, C, O>(
        &self,
        commands: &C,
        own: &mut O,
    ) -> Result<Option<C::Replay>, RuleError>
    where
        C: Commands<T>,
        O: OwnScope<T>,
    {
        match self {
            Self::Product(call) => commands.find_replay(call, own).await,
            Self::Capture | Self::Restore(_) | Self::Inverse(_) => Ok(None),
        }
    }

    // Step 8: the scopes beyond the intent's own that the command reaches, replayed or not.
    pub async fn declare<T, C, I, D>(
        &self,
        commands: &C,
        inverses: &I,
        discovery: &mut D,
    ) -> Result<Declared, RuleError>
    where
        C: Commands<T>,
        I: Inverses<T>,
        D: Discovery<T>,
    {
        match self {
            Self::Product(call) => commands.declare(call, discovery).await,
            Self::Inverse(call) => inverses.declare(call, discovery).await,
            Self::Capture | Self::Restore(_) => Ok(Declared::default()),
        }
    }

    // Step 8, under the locks: the answer of the replay step 7 found.
    pub async fn replay<T, C, L>(
        &self,
        commands: &C,
        replay: C::Replay,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError>
    where
        C: Commands<T>,
        L: Locked<T>,
    {
        match self {
            Self::Product(call) => commands.replay(call, replay, locked).await,
            Self::Capture | Self::Restore(_) | Self::Inverse(_) => {
                unreachable!("only a product's command has a replay rule")
            }
        }
    }

    // Step 8: a first call's run. A capture adds nothing to the intent's own deltas and answers write `[]`.
    pub async fn run<T, C, I, L>(
        &self,
        commands: &C,
        inverses: &I,
        working: &Working,
        epoch: &Epoch,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError>
    where
        C: Commands<T>,
        I: Inverses<T>,
        L: Locked<T>,
    {
        let call = match self {
            Self::Product(call) => return commands.run(call, locked).await,
            Self::Capture => return Ok(CommandOutcome::resolved(None)),
            Self::Restore(restore) => return restore::run(restore, working, epoch),
            Self::Inverse(call) => call,
        };

        if !inverses.proves(call) {
            return Err(Refusal::new(RefusalCode::Invalid).into());
        }

        let broken = Proof::new(working, epoch).broken_condition(call.evidence());
        let undo = match broken {
            Some(code) => Undo::Skipped(code),
            None => inverses.undo(call, locked).await?,
        };
        let (effects, write, outcome) = match undo {
            Undo::Applied { effects, write } => (effects, write, OperationOutcome::Applied),
            Undo::Skipped(code) => (Effects::new(), Vec::new(), OperationOutcome::Skipped(code)),
        };
        let detail = InverseDetail::new(vec![outcome]).to_json();
        Ok(CommandOutcome::new(effects, write, Some(detail)))
    }
}
