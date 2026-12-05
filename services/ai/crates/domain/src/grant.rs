use crate::{
    Accounting, Balance, Budget, BudgetKind, NanoUsd, Period, Plan, Principal, StaticCode, Tier,
    codes::labels,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantSource {
    Subscription,
    Owner,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantOutcome {
    Ok,
    Replay,
    Recorded,
    Conflict,
    NotFound,
}

labels!(GrantSource, GrantSource::Subscription => "subscription", GrantSource::Owner => "owner");
labels!(GrantOutcome, GrantOutcome::Ok => "ok", GrantOutcome::Replay => "replay", GrantOutcome::Recorded => "recorded_start", GrantOutcome::Conflict => "conflict", GrantOutcome::NotFound => "not_found");

impl GrantOutcome {
    pub fn answer(self) -> &'static str {
        match self {
            Self::Recorded => Self::Replay.as_str(),
            _ => self.as_str(),
        }
    }
}

pub struct Fund {
    pub reference: String,
    pub account_id: String,
    pub plan: Plan,
    pub period: Period,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FundDecision {
    Fund,
    Replay,
    Record { grant: i64, period: Period },
    Conflict,
}

impl FundDecision {
    pub fn outcome(self) -> GrantOutcome {
        match self {
            Self::Fund => GrantOutcome::Ok,
            Self::Replay => GrantOutcome::Replay,
            Self::Record { .. } => GrantOutcome::Recorded,
            Self::Conflict => GrantOutcome::Conflict,
        }
    }
}

impl Fund {
    pub fn decide(&self, existing: Option<&Grant>) -> Result<FundDecision, StaticCode> {
        if self.plan != Plan::One || self.reference.is_empty() || self.reference.len() > 256 {
            return Err(StaticCode::InvalidRequest);
        }
        Principal::new("account", self.account_id.clone())?;
        Period::new(self.period.start, self.period.end)?;
        let Some(grant) = existing else {
            return Ok(FundDecision::Fund);
        };
        if grant.account_id != self.account_id {
            return Ok(FundDecision::Conflict);
        }
        if grant.requested_start.is_some() {
            return Ok(if grant.period == self.period {
                FundDecision::Replay
            } else {
                FundDecision::Conflict
            });
        }
        if grant.period.end != self.period.end || self.period.start > grant.period.start {
            return Ok(FundDecision::Conflict);
        }
        Ok(FundDecision::Record {
            grant: grant.id,
            period: self.period,
        })
    }
}

#[derive(Clone)]
pub struct Grant {
    pub id: i64,
    pub reference: String,
    pub account_id: String,
    pub source: GrantSource,
    pub requested_start: Option<i64>,
    pub period: Period,
    pub closed_at: Option<i64>,
    pub budget_id: i64,
    pub amount: NanoUsd,
    pub spent: NanoUsd,
    pub held: NanoUsd,
}

impl Grant {
    pub fn in_force(&self, now: i64) -> bool {
        self.period.start <= now && now < self.expiry()
    }

    pub fn expiry(&self) -> i64 {
        self.closed_at
            .map_or(self.period.end, |closed_at| closed_at.min(self.period.end))
    }

    pub fn budget(&self) -> Budget {
        Budget {
            id: Some(self.budget_id),
            kind: BudgetKind::Grant,
            pool: None,
            period: Some(self.period),
            limit: self.amount,
            spent: self.spent,
            held: self.held,
        }
    }

    pub fn close_at(&self, instant: i64) -> Result<i64, StaticCode> {
        if instant < 0 {
            return Err(StaticCode::InvalidRequest);
        }
        Ok(self
            .closed_at
            .map_or(instant, |closed_at| closed_at.min(instant)))
    }
}

#[derive(Clone, Default)]
pub struct GrantsInForce(Vec<Grant>);

impl GrantsInForce {
    pub fn new(grants: Vec<Grant>, now: i64) -> Self {
        let mut grants: Vec<Grant> = grants
            .into_iter()
            .filter(|grant| grant.in_force(now))
            .collect();
        grants.sort_by(|left, right| {
            (left.expiry(), left.period.start, left.reference.as_bytes()).cmp(&(
                right.expiry(),
                right.period.start,
                right.reference.as_bytes(),
            ))
        });
        Self(grants)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn resetting(&self) -> Option<&Grant> {
        self.0
            .iter()
            .find(|grant| grant.source == GrantSource::Subscription)
            .or(self.0.first())
    }

    pub fn draw(&self, reservation: NanoUsd) -> Result<Option<&Grant>, StaticCode> {
        for grant in &self.0 {
            if grant.amount.remaining(grant.spent, grant.held)? >= reservation {
                return Ok(Some(grant));
            }
        }
        Ok(None)
    }

    pub fn grant_for(&self, reservation: NanoUsd) -> Result<&Grant, StaticCode> {
        self.draw(reservation)?.ok_or(BudgetKind::Grant.refusal())
    }

    pub fn balance(&self) -> Result<Option<Balance>, StaticCode> {
        let Some(resetting) = self.resetting() else {
            return Ok(None);
        };
        let mut balance = Balance {
            kind: BudgetKind::Grant,
            limit: NanoUsd::ZERO,
            spent: NanoUsd::ZERO,
            held: NanoUsd::ZERO,
            remaining: NanoUsd::ZERO,
            resets_at: Some(resetting.expiry()),
        };
        for grant in &self.0 {
            balance.limit = balance.limit.checked_add(grant.amount)?;
            balance.spent = balance.spent.checked_add(grant.spent)?;
            balance.held = balance.held.checked_add(grant.held)?;
            balance.remaining = balance
                .remaining
                .checked_add(grant.amount.remaining(grant.spent, grant.held)?)?;
        }
        Ok(Some(balance))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerGrantDecision {
    Existing,
    Fund,
    Cap,
}

pub fn owner_grant(
    active: bool,
    funded_this_month: bool,
    funded_accounts: u64,
    cap: u32,
) -> OwnerGrantDecision {
    if active || funded_this_month {
        return OwnerGrantDecision::Existing;
    }
    if funded_accounts >= u64::from(cap) {
        return OwnerGrantDecision::Cap;
    }
    OwnerGrantDecision::Fund
}

pub struct NewGrant {
    pub reference: String,
    pub account_id: String,
    pub source: GrantSource,
    pub period: Period,
    pub amount: NanoUsd,
}

impl Accounting {
    pub fn subscription_funding(&self, fund: &Fund) -> Result<NewGrant, StaticCode> {
        Ok(NewGrant {
            reference: fund.reference.clone(),
            account_id: fund.account_id.clone(),
            source: GrantSource::Subscription,
            period: fund.period,
            amount: self.tiers.row(Tier::One)?.amount,
        })
    }

    pub fn owner_grant_decision(
        &self,
        active: bool,
        funded_this_month: bool,
        funded_accounts: u64,
    ) -> OwnerGrantDecision {
        owner_grant(
            active,
            funded_this_month,
            funded_accounts,
            self.tiers.owner_grants_max,
        )
    }

    pub fn owner_funding(&self, account: &str, month: Period) -> Result<NewGrant, StaticCode> {
        Ok(NewGrant {
            reference: format!("{}:{}:{}", account.len(), account, month.start),
            account_id: account.to_owned(),
            source: GrantSource::Owner,
            period: month,
            amount: self.tiers.row(Tier::One)?.amount,
        })
    }
}
