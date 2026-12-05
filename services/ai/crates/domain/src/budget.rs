use crate::{Accounting, NanoUsd, Period, Provider, StaticCode, Tier, codes::labels};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetKind {
    Installation,
    AccountMonth,
    FreeMonth,
    FreeDay,
    Grant,
    BackgroundAccountMonth,
    BackgroundMonth,
    BackgroundDay,
}

labels!(BudgetKind, BudgetKind::Installation => "installation", BudgetKind::AccountMonth => "account_month", BudgetKind::FreeMonth => "free_month", BudgetKind::FreeDay => "free_day", BudgetKind::Grant => "grant", BudgetKind::BackgroundAccountMonth => "background_account_month", BudgetKind::BackgroundMonth => "background_month", BudgetKind::BackgroundDay => "background_day");

impl BudgetKind {
    pub const SHARED: [Self; 4] = [
        Self::FreeMonth,
        Self::FreeDay,
        Self::BackgroundMonth,
        Self::BackgroundDay,
    ];

    pub fn tier(self) -> Option<Tier> {
        match self {
            Self::Installation => Some(Tier::Anonymous),
            Self::AccountMonth => Some(Tier::Free),
            Self::BackgroundAccountMonth => Some(Tier::Background),
            Self::FreeMonth
            | Self::FreeDay
            | Self::Grant
            | Self::BackgroundMonth
            | Self::BackgroundDay => None,
        }
    }

    pub fn refusal(self) -> StaticCode {
        match self {
            Self::FreeMonth => StaticCode::FreeMonthExhausted,
            Self::FreeDay => StaticCode::FreeDayExhausted,
            Self::BackgroundMonth | Self::BackgroundDay => StaticCode::BackgroundExhausted,
            Self::Installation
            | Self::AccountMonth
            | Self::Grant
            | Self::BackgroundAccountMonth => StaticCode::SubjectExhausted,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Budget {
    pub id: Option<i64>,
    pub kind: BudgetKind,
    pub pool: Option<String>,
    pub period: Option<Period>,
    pub limit: NanoUsd,
    pub spent: NanoUsd,
    pub held: NanoUsd,
}

impl Budget {
    pub const THRESHOLDS: [u8; 3] = [50, 80, 95];

    pub fn unused(kind: BudgetKind, pool: Option<String>, period: Option<Period>) -> Self {
        Self {
            id: None,
            kind,
            pool,
            period,
            limit: NanoUsd::ZERO,
            spent: NanoUsd::ZERO,
            held: NanoUsd::ZERO,
        }
    }

    pub fn thresholds_reached(&self) -> Vec<u8> {
        let used = i128::from(self.spent.nanos()) + i128::from(self.held.nanos());
        Self::THRESHOLDS
            .into_iter()
            .filter(|percent| used * 100 >= i128::from(self.limit.nanos()) * i128::from(*percent))
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Balance {
    pub kind: BudgetKind,
    pub limit: NanoUsd,
    pub spent: NanoUsd,
    pub held: NanoUsd,
    pub remaining: NanoUsd,
    pub resets_at: Option<i64>,
}

impl Balance {
    pub fn of(budget: &Budget) -> Result<Self, StaticCode> {
        Ok(Self {
            kind: budget.kind,
            limit: budget.limit,
            spent: budget.spent,
            held: budget.held,
            remaining: budget.limit.remaining(budget.spent, budget.held)?,
            resets_at: budget.period.map(|period| period.end),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Draw {
    pub spent: NanoUsd,
    pub held: NanoUsd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegMove {
    pub reserved_before: NanoUsd,
    pub spent: i64,
    pub held: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Legs(Vec<NanoUsd>);

impl Legs {
    pub fn new(reserved_before: Vec<NanoUsd>) -> Result<Self, StaticCode> {
        if reserved_before.first() != Some(&NanoUsd::ZERO)
            || reserved_before.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(StaticCode::InvalidRequest);
        }
        Ok(Self(reserved_before))
    }

    pub fn count(&self) -> u32 {
        u32::try_from(self.0.len()).unwrap_or(u32::MAX)
    }

    pub fn moves(&self, from: Draw, to: Draw) -> Result<Vec<LegMove>, StaticCode> {
        Ok(self
            .0
            .iter()
            .zip(self.split(from)?)
            .zip(self.split(to)?)
            .map(|((reserved_before, from), to)| LegMove {
                reserved_before: *reserved_before,
                spent: to.spent.nanos() - from.spent.nanos(),
                held: to.held.nanos() - from.held.nanos(),
            })
            .collect())
    }

    fn split(&self, draw: Draw) -> Result<Vec<Draw>, StaticCode> {
        let mut left = draw;
        let mut legs = Vec::with_capacity(self.0.len());
        for pair in self.0.windows(2) {
            let reserved = pair[1].checked_sub(pair[0])?;
            let spent = left.spent.min(reserved);
            let held = left.held.min(reserved.checked_sub(spent)?);
            left = Draw {
                spent: left.spent.checked_sub(spent)?,
                held: left.held.checked_sub(held)?,
            };
            legs.push(Draw { spent, held });
        }
        legs.push(left);
        Ok(legs)
    }
}

#[derive(Clone, Debug)]
pub struct ProviderFuse {
    pub provider: Provider,
    pub spent: NanoUsd,
    pub limit: NanoUsd,
    pub paused: bool,
}
#[derive(Clone, Debug)]
pub struct BackgroundCeiling {
    pub spent: NanoUsd,
    pub held: NanoUsd,
    pub limit: NanoUsd,
}
impl BackgroundCeiling {
    pub fn remaining(&self) -> Result<NanoUsd, StaticCode> {
        self.limit.remaining(self.spent, self.held)
    }
}

impl Accounting {
    pub fn in_force(&self, budget: Budget, now: i64) -> Budget {
        Budget {
            limit: self.tiers.limit_in_force(&budget, now),
            ..budget
        }
    }

    pub fn fuse(&self, provider: Provider, spent: NanoUsd) -> ProviderFuse {
        ProviderFuse {
            provider,
            spent,
            limit: self.tiers.hourly_fuse,
            paused: spent > self.tiers.hourly_fuse,
        }
    }

    pub fn background_hour(&self, spent: NanoUsd, held: NanoUsd) -> BackgroundCeiling {
        BackgroundCeiling {
            spent,
            held,
            limit: self.tiers.background_hour,
        }
    }
}
