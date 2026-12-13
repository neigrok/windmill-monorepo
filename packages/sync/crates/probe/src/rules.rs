use std::future::{Future, ready};

use sync_server::errors::RuleError;
use sync_server::ports::product::{Change, Declared, Effects, IntentView, Locked, Rules};

use crate::binding::ProbeBinding;
use crate::tables::ProbeTables;

// The probe's rules. An intent's deltas reach no scope beyond their own, and the check is pending.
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
    ) -> impl Future<Output = Result<Effects, RuleError>> + Send {
        ready(Err(ProbeBinding::pending("rules")))
    }
}
