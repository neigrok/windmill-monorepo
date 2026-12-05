use crate::{
    Budget, BudgetKind, LIVE_SLICE, ModelRoute, NanoUsd, StaticCode, TextBudget, TokenUsage,
    codes::labels,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Anonymous,
    Free,
    One,
    Background,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelClass {
    Large,
    Medium,
    Small,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
}

labels!(Tier, Tier::Anonymous => "anonymous", Tier::Free => "free", Tier::One => "one", Tier::Background => "background");
labels!(ModelClass, ModelClass::Large => "large", ModelClass::Medium => "medium", ModelClass::Small => "small");
labels!(Provider, Provider::Anthropic => "anthropic", Provider::OpenAi => "openai");

#[derive(Clone, Debug)]
pub struct PoolRule {
    pub name: String,
    pub limit: NanoUsd,
}

#[derive(Clone, Debug)]
pub struct TierRule {
    pub tier: Tier,
    pub amount: NanoUsd,
    pub month_pool: Option<PoolRule>,
    pub day_pool: Option<PoolRule>,
    pub in_flight: u32,
    pub calls_per_minute: u32,
    pub output_ceiling: u32,
    pub text: [ModelClass; 3],
    pub transcription: bool,
}

#[derive(Clone, Debug)]
pub struct TextModel {
    pub class: ModelClass,
    pub provider: Provider,
    pub model: String,
}

#[derive(Clone, Debug)]
pub struct LiveModel {
    pub provider: Provider,
    pub model: String,
    pub delay: String,
}

impl LiveModel {
    pub fn route(&self) -> ModelRoute {
        ModelRoute {
            provider: self.provider,
            model: self.model.clone(),
            served: ModelClass::Small,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TierTable {
    pub rows: Vec<TierRule>,
    pub models: Vec<TextModel>,
    pub transcription: LiveModel,
    pub labels: Vec<String>,
    pub owner_grants_max: u32,
    pub hourly_fuse: NanoUsd,
    pub background_hour: NanoUsd,
}

impl TierTable {
    pub fn row(&self, tier: Tier) -> Result<&TierRule, StaticCode> {
        self.rows
            .iter()
            .find(|row| row.tier == tier)
            .ok_or(StaticCode::InvalidRequest)
    }

    pub fn route(&self, tier: Tier, requested: ModelClass) -> Result<ModelRoute, StaticCode> {
        let index = match requested {
            ModelClass::Large => 0,
            ModelClass::Medium => 1,
            ModelClass::Small => 2,
        };
        let served = self.row(tier)?.text[index];
        let model = self
            .models
            .iter()
            .find(|model| model.class == served)
            .ok_or(StaticCode::InvalidRequest)?;
        Ok(ModelRoute {
            provider: model.provider,
            model: model.model.clone(),
            served,
        })
    }

    pub fn limit_in_force(&self, budget: &Budget, now: i64) -> NanoUsd {
        if budget.period.is_some_and(|period| !period.contains(now)) {
            return budget.limit;
        }
        let pool = |background: bool, pick: fn(&TierRule) -> Option<&PoolRule>| {
            self.rows
                .iter()
                .filter(|row| (row.tier == Tier::Background) == background)
                .filter_map(pick)
                .find(|pool| budget.pool.as_deref() == Some(pool.name.as_str()))
                .map(|pool| pool.limit)
        };
        match budget.kind {
            BudgetKind::FreeMonth => pool(false, |row| row.month_pool.as_ref()),
            BudgetKind::FreeDay => pool(false, |row| row.day_pool.as_ref()),
            BudgetKind::BackgroundMonth => pool(true, |row| row.month_pool.as_ref()),
            BudgetKind::BackgroundDay => pool(true, |row| row.day_pool.as_ref()),
            own => own
                .tier()
                .and_then(|tier| self.row(tier).ok())
                .map(|row| row.amount),
        }
        .unwrap_or(budget.limit)
    }

    pub fn label(&self, label: &str) -> String {
        if self.labels.iter().any(|known| known == label) {
            return label.to_owned();
        }
        "other".to_owned()
    }

    pub fn validate(&self, prices: &PriceBook) -> Result<(), PolicyRule> {
        if self.owner_grants_max == 0 {
            return Err(PolicyRule("owner_grants_max"));
        }
        if self.hourly_fuse == NanoUsd::ZERO {
            return Err(PolicyRule("hourly_fuse"));
        }
        if self.background_hour == NanoUsd::ZERO || self.background_hour >= self.hourly_fuse {
            return Err(PolicyRule("background_hour"));
        }
        if !self.labels.iter().any(|label| label == "other") {
            return Err(PolicyRule("labels"));
        }
        for tier in [Tier::Anonymous, Tier::Free, Tier::One, Tier::Background] {
            if self.rows.iter().filter(|row| row.tier == tier).count() != 1 {
                return Err(PolicyRule("tier_rows"));
            }
            let row = self.row(tier).map_err(|_| PolicyRule("tier_rows"))?;
            if row.amount == NanoUsd::ZERO
                || row.in_flight == 0
                || row.calls_per_minute == 0
                || row.output_ceiling == 0
                || row.output_ceiling > i32::MAX as u32
            {
                return Err(PolicyRule("tier_limits"));
            }
            if tier == Tier::One {
                if row.month_pool.is_some() || row.day_pool.is_some() {
                    return Err(PolicyRule("one_pools"));
                }
            } else if row.transcription {
                return Err(PolicyRule("transcription_tier"));
            } else if row.month_pool.is_none() || row.day_pool.is_none() {
                return Err(PolicyRule("pools"));
            }
            if tier == Tier::Background && row.text.contains(&ModelClass::Large) {
                return Err(PolicyRule("background_large"));
            }
            for pool in [&row.month_pool, &row.day_pool].into_iter().flatten() {
                if pool.name.is_empty() || pool.name.len() > 64 || pool.limit == NanoUsd::ZERO {
                    return Err(PolicyRule("pool"));
                }
            }
            for peer in self
                .rows
                .iter()
                .filter(|peer| (peer.tier == Tier::Background) == (tier == Tier::Background))
            {
                for (pool, other) in [
                    (&row.month_pool, &peer.month_pool),
                    (&row.day_pool, &peer.day_pool),
                ] {
                    if let (Some(pool), Some(other)) = (pool, other)
                        && pool.name == other.name
                        && pool.limit != other.limit
                    {
                        return Err(PolicyRule("shared_pool"));
                    }
                }
            }
            for class in [ModelClass::Large, ModelClass::Medium, ModelClass::Small] {
                let route = self.route(tier, class).map_err(|_| PolicyRule("routes"))?;
                prices
                    .model(route.provider, &route.model)
                    .and_then(|price| price.token_rates(0))
                    .map_err(|_| PolicyRule("route_prices"))?;
            }
        }
        for model in &self.models {
            if self
                .models
                .iter()
                .filter(|other| other.class == model.class)
                .count()
                != 1
            {
                return Err(PolicyRule("model_classes"));
            }
        }
        prices
            .model(self.transcription.provider, &self.transcription.model)
            .and_then(ModelPrice::audio_rate)
            .map_err(|_| PolicyRule("transcription_price"))?;
        prices.validate()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyRule(pub &'static str);

const SECONDS_PER_MINUTE: u64 = 60;

#[derive(Clone, Copy, Debug)]
pub struct TokenRates {
    pub input: NanoUsd,
    pub output: NanoUsd,
    pub cache_write: NanoUsd,
    pub cache_write_1h: NanoUsd,
    pub cache_read: NanoUsd,
}

#[derive(Clone, Debug)]
pub struct ModelPrice {
    pub provider: Provider,
    pub model: String,
    pub tokens: Option<TokenRates>,
    pub long_prompt: Option<(u64, TokenRates)>,
    pub audio_per_minute: Option<NanoUsd>,
    pub audio_billing_verified: bool,
    pub source: String,
    pub checked_at: String,
}

impl ModelPrice {
    pub fn token_rates(&self, prompt_tokens: u64) -> Result<TokenRates, StaticCode> {
        if let Some((threshold, rates)) = self.long_prompt
            && prompt_tokens > threshold
        {
            return Ok(rates);
        }
        self.tokens.ok_or(StaticCode::InvalidRequest)
    }

    pub fn audio_rate(&self) -> Result<NanoUsd, StaticCode> {
        self.audio_per_minute.ok_or(StaticCode::InvalidRequest)
    }

    pub fn text_cost(&self, usage: TokenUsage) -> Result<NanoUsd, StaticCode> {
        let prompt = usage
            .input
            .checked_add(usage.cache_write)
            .and_then(|v| v.checked_add(usage.cache_write_1h))
            .and_then(|v| v.checked_add(usage.cache_read))
            .ok_or(StaticCode::UnpricedUsage)?;
        let rates = self
            .token_rates(prompt)
            .map_err(|_| StaticCode::UnpricedUsage)?;
        [
            (rates.input, usage.input),
            (rates.output, usage.output),
            (rates.cache_write, usage.cache_write),
            (rates.cache_write_1h, usage.cache_write_1h),
            (rates.cache_read, usage.cache_read),
        ]
        .into_iter()
        .try_fold(NanoUsd::ZERO, |cost, (rate, count)| {
            cost.checked_add(rate.checked_mul(count)?)
        })
        .map_err(|_| StaticCode::UnpricedUsage)
    }

    pub fn audio_cost(&self, seconds: u64) -> Result<NanoUsd, StaticCode> {
        self.audio_rate()?.ratio_ceil(seconds, SECONDS_PER_MINUTE)
    }

    pub fn reserve_audio(&self, slices: u32) -> Result<NanoUsd, StaticCode> {
        self.audio_cost(u64::from(slices) * LIVE_SLICE)
    }

    pub fn audio_seconds(&self, amount: NanoUsd) -> Result<u64, StaticCode> {
        let rate = self.audio_rate()?.nanos().max(1);
        Ok(u64::try_from(
            i128::from(amount.nanos()) * i128::from(SECONDS_PER_MINUTE) / i128::from(rate),
        )
        .unwrap_or(u64::MAX))
    }

    pub fn reserve_text(
        &self,
        request: TextBudget,
        ceiling: u32,
    ) -> Result<TextReservation, StaticCode> {
        let maximum = request.max_tokens.min(ceiling);
        let minimum = request.min_tokens.unwrap_or(maximum);
        if minimum == 0 || maximum == 0 || minimum > maximum {
            return Err(StaticCode::InvalidRequest);
        }
        let input = request
            .input_tokens
            .checked_mul(102)
            .and_then(|v| v.checked_add(99))
            .map(|v| v / 100)
            .and_then(|v| v.checked_add(64))
            .ok_or(StaticCode::InvalidRequest)?;
        let rates = self.token_rates(input)?;
        let input_cost = if request.cache {
            rates.cache_write
        } else {
            rates.input
        }
        .checked_mul(input)?;
        Ok(TextReservation {
            input: input_cost,
            output: rates.output,
            minimum,
            maximum,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TextReservation {
    input: NanoUsd,
    output: NanoUsd,
    minimum: u32,
    maximum: u32,
}

impl TextReservation {
    pub fn least(self) -> Result<NanoUsd, StaticCode> {
        self.input
            .checked_add(self.output.checked_mul(u64::from(self.minimum))?)
    }

    pub fn fit(self, budgets: &[(NanoUsd, StaticCode)]) -> Result<(u32, NanoUsd), StaticCode> {
        let minimum_cost = self.least()?;
        let maximum_cost = self
            .input
            .checked_add(self.output.checked_mul(u64::from(self.maximum))?)?;
        let mut cap = self.maximum;
        for (remaining, refusal) in budgets {
            if minimum_cost > *remaining {
                return Err(*refusal);
            }
            if maximum_cost > *remaining && self.output > NanoUsd::ZERO {
                let affordable = remaining.checked_sub(self.input)?.nanos() / self.output.nanos();
                cap = cap.min(u32::try_from(affordable).unwrap_or(u32::MAX));
            }
        }
        Ok((
            cap,
            self.input
                .checked_add(self.output.checked_mul(u64::from(cap))?)?,
        ))
    }
}

#[derive(Clone, Debug)]
pub struct PriceBook {
    pub version: String,
    pub models: Vec<ModelPrice>,
}

impl PriceBook {
    pub fn model(&self, provider: Provider, model: &str) -> Result<&ModelPrice, StaticCode> {
        self.models
            .iter()
            .find(|price| price.provider == provider && price.model == model)
            .ok_or(StaticCode::InvalidRequest)
    }

    pub fn validate(&self) -> Result<(), PolicyRule> {
        if self.version.is_empty() || self.version.len() > 64 {
            return Err(PolicyRule("price_version"));
        }
        for model in &self.models {
            if model.model.is_empty()
                || model.model.len() > 128
                || model.source.is_empty()
                || model.checked_at.is_empty()
                || (model.tokens.is_none() && model.audio_per_minute.is_none())
                || self
                    .models
                    .iter()
                    .filter(|price| price.provider == model.provider && price.model == model.model)
                    .count()
                    != 1
            {
                return Err(PolicyRule("price_models"));
            }
        }
        Ok(())
    }
}
