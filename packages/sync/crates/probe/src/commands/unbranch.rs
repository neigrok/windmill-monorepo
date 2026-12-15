use std::collections::BTreeSet;

use sync_core::id::ScopeKey;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Commands, Declared, Locked, Replay,
};

use crate::commands::arguments::Arguments;
use crate::tables::ProbeTables;

// `probe.unbranch`, the inverse of a branch: it takes back the title of both trees a branch titled.
#[derive(Default)]
pub struct UnbranchBoard;

impl UnbranchBoard {
    pub fn new() -> Self {
        Self
    }
}

impl<T: ProbeTables> Commands<T> for UnbranchBoard {
    async fn find_replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<Option<Replay>, RuleError> {
        Ok(None)
    }

    async fn declare<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<Declared, RuleError> {
        let args = Arguments::new(call);
        let input = args.within("input")?;

        let parent = ScopeKey::tree(&input.tree("parent")?);
        let child = ScopeKey::tree(&input.tree("child")?);
        Ok(Declared::new(BTreeSet::from([parent, child])))
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        unreachable!(
            "admission runs no inverse before `restore` brings the evidence it runs behind"
        )
    }
}
