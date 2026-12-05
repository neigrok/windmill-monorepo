use crate::{
    BackgroundCeiling, Budget, BudgetKind, Call, CallState, Grant, NanoUsd, ProviderFuse,
    StaticCode,
};

#[derive(Clone, Debug, PartialEq)]
pub enum LedgerEvent {
    Threshold {
        budget_id: i64,
        kind: BudgetKind,
        limit: NanoUsd,
        percent: u8,
    },
    OwnerGrant {
        outcome: &'static str,
    },
    InstallationBind {
        outcome: &'static str,
    },
    SweepEnd {
        call_id: i64,
        state: CallState,
    },
    SweepFailed {
        call_id: i64,
        code: StaticCode,
        cause: Option<String>,
    },
    ThresholdUnreadable,
}

#[derive(Clone, Debug, Default)]
pub struct Preparation {
    pub events: Vec<LedgerEvent>,
}

#[derive(Clone, Debug, Default)]
pub struct SweepOutcome {
    pub failures: Vec<LedgerEvent>,
    pub deleted: u64,
}

pub struct PrincipalLedger {
    pub budgets: Vec<Budget>,
    pub grants: Vec<Grant>,
    pub installations: Vec<String>,
    pub calls: Vec<Call>,
}

#[derive(Clone, Debug)]
pub struct SharedLedger {
    pub budgets: Vec<Budget>,
    pub fuses: Vec<ProviderFuse>,
    pub background_hour: BackgroundCeiling,
}
