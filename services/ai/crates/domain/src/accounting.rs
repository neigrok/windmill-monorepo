use crate::{
    Admission, AllowancePeriod, BackgroundCeiling, Budget, BudgetKind, Draw, Fund, GrantSource,
    GrantsInForce, Identity, ModelPrice, ModelRoute, NanoUsd, OwnerGrantDecision, Period, Plan,
    PolicyRule, PoolRule, PriceBook, Principal, Provider, ProviderFuse, Reservation, Scope,
    StaticCode, Tier, TierRule, TierTable, admission::Own, admission_gate,
};

pub struct Accounting {
    tiers: TierTable,
    prices: PriceBook,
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

pub struct NewGrant {
    pub reference: String,
    pub account_id: String,
    pub source: GrantSource,
    pub period: Period,
    pub amount: NanoUsd,
}

impl Accounting {
    pub fn new(tiers: TierTable, prices: PriceBook) -> Result<Self, PolicyRule> {
        tiers.validate(&prices)?;
        Ok(Self { tiers, prices })
    }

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

    pub fn subscription_funding(&self, fund: &Fund) -> Result<NewGrant, StaticCode> {
        Ok(NewGrant {
            reference: fund.reference.clone(),
            account_id: fund.account_id.clone(),
            source: GrantSource::Subscription,
            period: fund.period,
            amount: self.tiers.row(Tier::One)?.amount,
        })
    }

    pub fn owner_grant(
        &self,
        active: bool,
        funded_this_month: bool,
        funded_accounts: u64,
    ) -> OwnerGrantDecision {
        if active || funded_this_month {
            return OwnerGrantDecision::Existing;
        }
        if funded_accounts >= u64::from(self.tiers.owner_grants_max) {
            return OwnerGrantDecision::Cap;
        }
        OwnerGrantDecision::Fund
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
