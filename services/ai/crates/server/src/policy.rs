use ai_domain::*;
use ai_providers::{Effort, ModelProfile, Reasoning};
use serde::Deserialize;

pub struct Policy {
    pub tiers: TierTable,
    pub prices: PriceBook,
    pub profiles: Vec<ModelProfile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TiersIn {
    owner_grants_max: u32,
    hourly_fuse: String,
    labels: Vec<String>,
    transcription: LiveIn,
    models: Vec<ModelIn>,
    rows: Vec<RowIn>,
    background: BackgroundIn,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LiveIn {
    provider: String,
    model: String,
    delay: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelIn {
    class: String,
    provider: String,
    model: String,
    reasoning: String,
    efforts: Vec<String>,
    image_token_ceiling: u64,
    tool_overhead_tokens: u64,
    count_source: Vec<String>,
    count_checked_at: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowIn {
    tier: String,
    amount: String,
    month_pool: Option<PoolIn>,
    day_pool: Option<PoolIn>,
    in_flight: u32,
    calls_per_minute: u32,
    output_ceiling: u32,
    text: [String; 3],
    transcription: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackgroundIn {
    amount: String,
    month: String,
    day: String,
    hour: String,
    in_flight: u32,
    calls_per_minute: u32,
    output_ceiling: u32,
    text: [String; 3],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PoolIn {
    name: String,
    limit: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PricesIn {
    version: String,
    models: Vec<PriceIn>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PriceIn {
    provider: String,
    model: String,
    tokens: Option<RatesIn>,
    long_prompt: Option<LongIn>,
    audio_per_minute: Option<String>,
    audio_billing_verified: bool,
    source: String,
    checked_at: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RatesIn {
    input: String,
    output: String,
    cache_write: String,
    cache_write_1h: String,
    cache_read: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LongIn {
    threshold: u64,
    tokens: RatesIn,
}

impl RatesIn {
    fn domain(self) -> Result<TokenRates, StaticCode> {
        Ok(TokenRates {
            input: NanoUsd::from_usd(&self.input)?,
            output: NanoUsd::from_usd(&self.output)?,
            cache_write: NanoUsd::from_usd(&self.cache_write)?,
            cache_write_1h: NanoUsd::from_usd(&self.cache_write_1h)?,
            cache_read: NanoUsd::from_usd(&self.cache_read)?,
        })
    }
}

impl PoolIn {
    fn domain(self) -> Result<PoolRule, StaticCode> {
        Ok(PoolRule {
            name: self.name,
            limit: NanoUsd::from_usd(&self.limit)?,
        })
    }
}

impl RowIn {
    fn domain(self) -> Result<TierRule, StaticCode> {
        Ok(TierRule {
            tier: Tier::parse(&self.tier)?,
            amount: NanoUsd::from_usd(&self.amount)?,
            month_pool: self.month_pool.map(PoolIn::domain).transpose()?,
            day_pool: self.day_pool.map(PoolIn::domain).transpose()?,
            in_flight: self.in_flight,
            calls_per_minute: self.calls_per_minute,
            output_ceiling: self.output_ceiling,
            text: [
                ModelClass::parse(&self.text[0])?,
                ModelClass::parse(&self.text[1])?,
                ModelClass::parse(&self.text[2])?,
            ],
            transcription: self.transcription,
        })
    }
}

impl BackgroundIn {
    fn domain(&self) -> Result<TierRule, StaticCode> {
        let pool = |limit: &str| {
            Ok::<_, StaticCode>(PoolRule {
                name: "background".to_owned(),
                limit: NanoUsd::from_usd(limit)?,
            })
        };
        Ok(TierRule {
            tier: Tier::Background,
            amount: NanoUsd::from_usd(&self.amount)?,
            month_pool: Some(pool(&self.month)?),
            day_pool: Some(pool(&self.day)?),
            in_flight: self.in_flight,
            calls_per_minute: self.calls_per_minute,
            output_ceiling: self.output_ceiling,
            text: [
                ModelClass::parse(&self.text[0])?,
                ModelClass::parse(&self.text[1])?,
                ModelClass::parse(&self.text[2])?,
            ],
            transcription: false,
        })
    }
}

impl ModelIn {
    fn domain(self) -> Result<(TextModel, ModelProfile), PolicyRule> {
        let model = TextModel {
            class: ModelClass::parse(&self.class).map_err(|_| PolicyRule("model_values"))?,
            provider: Provider::parse(&self.provider).map_err(|_| PolicyRule("model_values"))?,
            model: self.model.clone(),
        };
        if model.provider != Provider::Anthropic {
            return Err(PolicyRule("text_provider"));
        }
        let allowed = ["low", "medium", "high", "xhigh", "max"];
        let mut last = None;
        for effort in &self.efforts {
            let rank = allowed
                .iter()
                .position(|value| *value == effort)
                .ok_or(PolicyRule("efforts"))?;
            if last.is_some_and(|previous| previous >= rank) {
                return Err(PolicyRule("efforts"));
            }
            last = Some(rank);
        }
        if self.image_token_ceiling == 0
            || self.tool_overhead_tokens == 0
            || (self.count_source.is_empty() || self.count_source.iter().any(String::is_empty))
            || self.count_checked_at.is_empty()
        {
            return Err(PolicyRule("model_profile"));
        }
        let max_effort = match self.efforts.last().map(String::as_str) {
            Some("low") => Effort::Low,
            Some("medium") => Effort::Medium,
            Some("high") => Effort::High,
            Some("xhigh") => Effort::Xhigh,
            Some("max") => Effort::Max,
            _ => return Err(PolicyRule("efforts")),
        };
        let profile = ModelProfile {
            model: self.model,
            reasoning: match self.reasoning.as_str() {
                "adaptive" => Reasoning::Adaptive,
                "disabled" => Reasoning::Disabled,
                "budget" => Reasoning::Budget,
                _ => return Err(PolicyRule("reasoning")),
            },
            max_effort,
            image_token_ceiling: self.image_token_ceiling,
            tool_overhead_tokens: self.tool_overhead_tokens,
        };
        Ok((model, profile))
    }
}

impl PriceIn {
    fn domain(self) -> Result<ModelPrice, StaticCode> {
        Ok(ModelPrice {
            provider: Provider::parse(&self.provider)?,
            model: self.model,
            tokens: self.tokens.map(RatesIn::domain).transpose()?,
            long_prompt: self
                .long_prompt
                .map(|value| Ok::<_, StaticCode>((value.threshold, value.tokens.domain()?)))
                .transpose()?,
            audio_per_minute: self
                .audio_per_minute
                .map(|value| NanoUsd::from_usd(&value))
                .transpose()?,
            audio_billing_verified: self.audio_billing_verified,
            source: self.source,
            checked_at: self.checked_at,
        })
    }
}

impl Policy {
    pub fn parse(tiers: &str, prices: &str) -> Result<Self, PolicyRule> {
        let tiers: TiersIn = toml::from_str(tiers).map_err(|_| PolicyRule("tiers_format"))?;
        let prices: PricesIn = toml::from_str(prices).map_err(|_| PolicyRule("prices_format"))?;
        let mut rows = tiers
            .rows
            .into_iter()
            .map(RowIn::domain)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| PolicyRule("tier_values"))?;
        rows.push(
            tiers
                .background
                .domain()
                .map_err(|_| PolicyRule("background_values"))?,
        );
        let (models, profiles) = tiers
            .models
            .into_iter()
            .map(ModelIn::domain)
            .collect::<Result<(Vec<_>, Vec<_>), _>>()?;
        let transcription = LiveModel {
            provider: Provider::parse(&tiers.transcription.provider)
                .map_err(|_| PolicyRule("transcription_provider"))?,
            model: tiers.transcription.model,
            delay: tiers.transcription.delay,
        };
        if transcription.provider != Provider::OpenAi {
            return Err(PolicyRule("transcription_provider"));
        }
        let tiers = TierTable {
            rows,
            models,
            transcription,
            labels: tiers.labels,
            owner_grants_max: tiers.owner_grants_max,
            hourly_fuse: NanoUsd::from_usd(&tiers.hourly_fuse)
                .map_err(|_| PolicyRule("hourly_fuse"))?,
            background_hour: NanoUsd::from_usd(&tiers.background.hour)
                .map_err(|_| PolicyRule("background_hour"))?,
        };
        let prices = PriceBook {
            version: prices.version,
            models: prices
                .models
                .into_iter()
                .map(PriceIn::domain)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| PolicyRule("price_values"))?,
        };
        tiers.validate(&prices)?;
        Ok(Self {
            tiers,
            prices,
            profiles,
        })
    }
}
