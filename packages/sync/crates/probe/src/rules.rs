use std::future::{Future, ready};

use sync_server::errors::RuleError;
use sync_server::ports::product::{
    Change, Declared, Effects, IntentView, Locked, Rules, ServerDelta,
};

use crate::tables::ProbeTables;

// The probe's rules admit everything until admission-rules: no reach, no check effects.
#[derive(Default)]
pub struct ProbeRules;

impl ProbeRules {
    pub fn new() -> Self {
        Self
    }
}

impl<T: ProbeTables> Rules<T> for ProbeRules {
    fn declare<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _locked: &mut L,
    ) -> impl Future<Output = Result<Declared, RuleError>> + Send {
        ready(Ok(Declared::default()))
    }

    fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        _locked: &mut L,
    ) -> impl Future<Output = Result<Effects<ServerDelta>, RuleError>> + Send {
        ready(Ok(Effects::new()))
    }
}
