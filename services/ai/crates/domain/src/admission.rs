use crate::{
    Accounting, Attempt, BackgroundCeiling, Balance, Budget, BudgetKind, Call, CallerId,
    Capability, Draw, GrantSource, GrantsInForce, Identity, ModelClass, ModelPrice, ModelRoute,
    NanoUsd, Period, Plan, PoolRule, Principal, ProviderFuse, StaticCode, Tier, TierRule,
    codes::labels,
};

#[derive(Clone, Copy, Debug)]
pub struct TextBudget {
    pub input_tokens: u64,
    pub max_tokens: u32,
    pub min_tokens: Option<u32>,
    pub cache: bool,
}

#[derive(Clone, Debug)]
pub enum Reservation {
    Text(TextBudget),
    Transcription,
}

impl Reservation {
    pub fn capability(&self) -> Capability {
        match self {
            Self::Text(_) => Capability::Text,
            Self::Transcription => Capability::Transcription,
        }
    }
}

#[derive(Clone)]
pub struct Admission {
    pub attempt: Attempt,
    pub identity: Identity,
    pub caller_id: CallerId,
    pub label: String,
    pub requested: ModelClass,
    pub expected_route: ModelRoute,
    pub reservation: Reservation,
}

pub enum AdmissionOutcome {
    Admitted(Call),
    Existing(Call),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllowancePeriod {
    Lifetime,
    CalendarMonthUtc,
    BillingPeriod,
}

labels!(AllowancePeriod, AllowancePeriod::Lifetime => "lifetime", AllowancePeriod::CalendarMonthUtc => "calendar_month_utc", AllowancePeriod::BillingPeriod => "billing_period");

#[derive(Clone, Debug)]
pub struct Allowance {
    pub tier: Tier,
    pub period: AllowancePeriod,
    pub limit: NanoUsd,
    pub used: NanoUsd,
    pub reserved: NanoUsd,
    pub remaining: NanoUsd,
    pub resets_at: Option<i64>,
    pub budget_resets_at: Option<i64>,
    pub code: StaticCode,
    pub text: [ModelClass; 3],
    pub transcription: bool,
}

pub fn replay_call(existing: Capability, requested: Capability) -> Result<(), StaticCode> {
    if existing != requested || requested == Capability::Transcription {
        return Err(StaticCode::Conflict);
    }
    Ok(())
}

fn funded(capability: Capability, transcription: bool) -> Result<(), StaticCode> {
    if capability == Capability::Transcription && !transcription {
        return Err(StaticCode::FundingRequired);
    }
    Ok(())
}

impl Allowance {
    pub fn admits(&self, capability: Capability) -> Result<(), StaticCode> {
        funded(capability, self.transcription)?;
        if self.code != StaticCode::Ok {
            return Err(self.code);
        }
        Ok(())
    }
}

pub fn admission_gate(
    bound: bool,
    capability: Capability,
    tier: &TierRule,
    in_flight: u64,
) -> Result<(), StaticCode> {
    if bound {
        return Err(StaticCode::DeviceBound);
    }
    funded(capability, tier.transcription)?;
    if in_flight >= u64::from(tier.in_flight) {
        return Err(StaticCode::ConcurrencyExhausted);
    }
    Ok(())
}

pub struct ScopeNeeds {
    pub grants: Option<String>,
    pub own: Budget,
    pub installations: Option<Period>,
    pub month: Option<Budget>,
    pub day: Option<Budget>,
    pub binding: bool,
    pub hour: bool,
    tier: Tier,
    period: AllowancePeriod,
    rule: TierRule,
}

pub struct ScopeRows {
    pub own: Budget,
    pub installations: Draw,
    pub month: Option<Budget>,
    pub day: Option<Budget>,
    pub bound: bool,
    pub hour: Option<BackgroundCeiling>,
    pub in_flight: u64,
}

impl ScopeNeeds {
    pub fn scope(self, rows: ScopeRows) -> Result<Scope, StaticCode> {
        Ok(Scope {
            tier: self.tier,
            period: self.period,
            rule: self.rule,
            own: Own::Budget(Budget {
                spent: rows.own.spent.checked_add(rows.installations.spent)?,
                held: rows.own.held.checked_add(rows.installations.held)?,
                ..rows.own
            }),
            month: rows.month,
            day: rows.day,
            hour: rows.hour,
            in_flight: rows.in_flight,
            bound: rows.bound,
        })
    }
}

pub struct Scope {
    tier: Tier,
    period: AllowancePeriod,
    rule: TierRule,
    own: Own,
    month: Option<Budget>,
    day: Option<Budget>,
    hour: Option<BackgroundCeiling>,
    in_flight: u64,
    bound: bool,
}

enum Own {
    Budget(Budget),
    Grants(GrantsInForce),
}

impl Own {
    fn balance(&self) -> Result<Balance, StaticCode> {
        match self {
            Self::Budget(budget) => Balance::of(budget),
            Self::Grants(grants) => grants.balance()?.ok_or(StaticCode::AccountingUnavailable),
        }
    }

    fn draw(&self, reservation: NanoUsd) -> Result<Budget, StaticCode> {
        match self {
            Self::Budget(budget) => Ok(budget.clone()),
            Self::Grants(grants) => Ok(grants.grant_for(reservation)?.budget()),
        }
    }
}

struct Room {
    remaining: NanoUsd,
    refusal: StaticCode,
    resets_at: Option<i64>,
}

impl Room {
    fn of(balance: &Balance) -> Self {
        Self {
            remaining: balance.remaining,
            refusal: balance.kind.refusal(),
            resets_at: balance.resets_at,
        }
    }
}

impl Scope {
    pub fn allowance(&self) -> Result<Allowance, StaticCode> {
        let own = self.own.balance()?;
        let (code, budget_resets_at) =
            match admission_gate(self.bound, Capability::Text, &self.rule, self.in_flight) {
                Err(code) => (code, None),
                Ok(()) => self
                    .rooms(&own)?
                    .into_iter()
                    .find(|room| room.remaining == NanoUsd::ZERO)
                    .map_or((StaticCode::Ok, None), |room| {
                        (room.refusal, room.resets_at)
                    }),
            };
        Ok(Allowance {
            tier: self.tier,
            period: self.period,
            limit: own.limit,
            used: own.spent,
            reserved: own.held,
            remaining: own.remaining,
            resets_at: own.resets_at,
            budget_resets_at,
            code,
            text: self.rule.text,
            transcription: self.rule.transcription,
        })
    }

    fn rooms(&self, own: &Balance) -> Result<Vec<Room>, StaticCode> {
        let mut rooms = vec![Room::of(own)];
        for budget in self.month.iter().chain(&self.day) {
            rooms.push(Room::of(&Balance::of(budget)?));
        }
        if let Some(hour) = &self.hour {
            rooms.push(Room {
                remaining: hour.remaining()?,
                refusal: StaticCode::BackgroundHour,
                resets_at: None,
            });
        }
        Ok(rooms)
    }

    fn limits(&self, own: &Budget) -> Result<Vec<(NanoUsd, StaticCode)>, StaticCode> {
        Ok(self
            .rooms(&Balance::of(own)?)?
            .into_iter()
            .map(|room| (room.remaining, room.refusal))
            .collect())
    }
}

pub struct AdmissionPlan<'a> {
    pub tier: Tier,
    pub route: ModelRoute,
    pub price: &'a ModelPrice,
    pub price_version: &'a str,
    pub label: String,
    pub reservation: NanoUsd,
    pub max_tokens: Option<u32>,
    pub slices: u32,
    pub budgets: Vec<Budget>,
    pub month: Period,
}

impl Accounting {
    pub fn needs(&self, identity: &Identity, now: i64) -> Result<ScopeNeeds, StaticCode> {
        let month = Period::month(now)?;
        let day = Period::day(now)?;
        let background = identity.background();
        let (own, own_period, period, grants) = match &identity.principal {
            _ if background => (
                BudgetKind::BackgroundAccountMonth,
                Some(month),
                AllowancePeriod::CalendarMonthUtc,
                None,
            ),
            Principal::Installation(_) => (
                BudgetKind::Installation,
                None,
                AllowancePeriod::Lifetime,
                None,
            ),
            Principal::Account(account) => (
                BudgetKind::AccountMonth,
                Some(month),
                AllowancePeriod::CalendarMonthUtc,
                (identity.plan == Plan::One).then(|| account.clone()),
            ),
        };
        let tier = own.tier().ok_or(StaticCode::AccountingUnavailable)?;
        let rule = self.tiers.row(tier)?.clone();
        let (month_pool, day_pool) = if background {
            (BudgetKind::BackgroundMonth, BudgetKind::BackgroundDay)
        } else {
            (BudgetKind::FreeMonth, BudgetKind::FreeDay)
        };
        let pool = |kind, rule: &Option<PoolRule>, period| {
            rule.as_ref().map(|pool| {
                self.in_force(
                    Budget::unused(kind, Some(pool.name.clone()), Some(period)),
                    now,
                )
            })
        };
        Ok(ScopeNeeds {
            grants,
            own: self.in_force(Budget::unused(own, None, own_period), now),
            installations: (tier == Tier::Free).then_some(month),
            month: pool(month_pool, &rule.month_pool, month),
            day: pool(day_pool, &rule.day_pool, day),
            binding: tier == Tier::Anonymous,
            hour: background,
            tier,
            period,
            rule,
        })
    }

    pub fn granted(
        &self,
        grants: GrantsInForce,
        in_flight: u64,
    ) -> Result<Option<Scope>, StaticCode> {
        let Some(source) = grants.resetting().map(|grant| grant.source) else {
            return Ok(None);
        };
        Ok(Some(Scope {
            tier: Tier::One,
            period: match source {
                GrantSource::Owner => AllowancePeriod::CalendarMonthUtc,
                GrantSource::Subscription => AllowancePeriod::BillingPeriod,
            },
            rule: self.tiers.row(Tier::One)?.clone(),
            own: Own::Grants(grants),
            month: None,
            day: None,
            hour: None,
            in_flight,
            bound: false,
        }))
    }

    pub fn route(&self, scope: &Scope, request: &Admission) -> Result<ModelRoute, StaticCode> {
        admission_gate(
            scope.bound,
            request.reservation.capability(),
            &scope.rule,
            scope.in_flight,
        )?;
        match request.reservation {
            Reservation::Text(_) => self.tiers.route(scope.tier, request.requested),
            Reservation::Transcription => Ok(ModelRoute {
                provider: self.tiers.transcription.provider,
                model: self.tiers.transcription.model.clone(),
                served: request.requested,
            }),
        }
    }

    pub fn admission(
        &self,
        scope: &Scope,
        request: &Admission,
        route: ModelRoute,
        fuse: &ProviderFuse,
        now: i64,
    ) -> Result<AdmissionPlan<'_>, StaticCode> {
        if fuse.paused {
            return Err(StaticCode::Paused);
        }
        let price = self.prices.model(route.provider, &route.model)?;
        let (max_tokens, reservation, slices, own) = match request.reservation {
            Reservation::Text(text) => {
                let text = price.reserve_text(text, scope.rule.output_ceiling)?;
                let own = scope.own.draw(text.least()?)?;
                let (cap, cost) = text.fit(&scope.limits(&own)?)?;
                (Some(cap), cost, 0, own)
            }
            Reservation::Transcription => {
                let cost = price.reserve_audio(1)?;
                let own = scope.own.draw(cost)?;
                if let Some((_, refusal)) = scope
                    .limits(&own)?
                    .into_iter()
                    .find(|(remaining, _)| cost > *remaining)
                {
                    return Err(refusal);
                }
                (None, cost, 1, own)
            }
        };
        Ok(AdmissionPlan {
            tier: scope.tier,
            route,
            price,
            price_version: &self.prices.version,
            label: self.tiers.label(&request.label),
            reservation,
            max_tokens,
            slices,
            budgets: [Some(own), scope.month.clone(), scope.day.clone()]
                .into_iter()
                .flatten()
                .collect(),
            month: Period::month(now)?,
        })
    }
}
