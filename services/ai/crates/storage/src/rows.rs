use crate::{Cause, LedgerError};
use ai_domain::*;
use sqlx::{Decode, Postgres, Row, Type, postgres::PgRow};

pub(crate) fn value<'r, T: Decode<'r, Postgres> + Type<Postgres>>(
    row: &'r PgRow,
    name: &str,
) -> Result<T, LedgerError> {
    row.try_get(name).map_err(LedgerError::from)
}

pub(crate) fn parsed<'r, V: Decode<'r, Postgres> + Type<Postgres>, T>(
    row: &'r PgRow,
    name: &str,
    parse: impl FnOnce(V) -> Result<T, StaticCode>,
) -> Result<T, LedgerError> {
    parse(value(row, name)?).map_err(|_| Cause::Decode.into())
}

pub(crate) fn money(row: &PgRow, name: &str) -> Result<NanoUsd, LedgerError> {
    NanoUsd::new(value(row, name)?).map_err(|_| Cause::Decode.into())
}

pub(crate) fn budget_key(kind: BudgetKind, owner: &str, period: Option<Period>) -> String {
    format!(
        "{}:{}:{owner}:{}",
        kind.as_str(),
        owner.len(),
        period.map_or(0, |period| period.start)
    )
}

pub(crate) fn budget_owner(kind: BudgetKind, key: &str) -> Option<&str> {
    let (length, rest) = key
        .strip_prefix(kind.as_str())?
        .strip_prefix(':')?
        .split_once(':')?;
    rest.get(..length.parse().ok()?)
}

pub(crate) fn grant_budget_key(source: GrantSource, reference: &str, period: Period) -> String {
    budget_key(
        BudgetKind::Grant,
        &format!("{}:{}:{reference}", source.as_str(), reference.len()),
        Some(period),
    )
}

pub(crate) fn budget(row: &PgRow, tiers: &TierTable, now: i64) -> Result<Budget, LedgerError> {
    let start: Option<i64> = value(row, "period_start")?;
    let end: Option<i64> = value(row, "period_end")?;
    let period = match (start, end) {
        (Some(start), Some(end)) => Some(Period::new(start, end).map_err(|_| Cause::Decode)?),
        (None, None) => None,
        _ => return Err(Cause::Decode.into()),
    };
    let kind = parsed(row, "kind", BudgetKind::parse)?;
    let pool = if BudgetKind::SHARED.contains(&kind) {
        budget_owner(kind, value(row, "budget_key")?).map(str::to_owned)
    } else {
        None
    };
    let stored = Budget {
        id: Some(value(row, "id")?),
        kind,
        pool,
        period,
        limit: money(row, "limit_nanos")?,
        spent: money(row, "spent")?,
        held: money(row, "held")?,
    };
    Ok(Budget {
        limit: tiers.limit_in_force(&stored, now),
        ..stored
    })
}

pub(crate) fn grant(row: &PgRow) -> Result<Grant, LedgerError> {
    Ok(Grant {
        id: value(row, "id")?,
        reference: value(row, "reference")?,
        account_id: value(row, "account_id")?,
        source: parsed(row, "source", GrantSource::parse)?,
        requested_start: value(row, "requested_start")?,
        period: Period::new(value(row, "period_start")?, value(row, "period_end")?)
            .map_err(|_| Cause::Decode)?,
        closed_at: value(row, "closed_at")?,
        budget_id: value(row, "budget_id")?,
        amount: money(row, "limit_nanos")?,
        spent: money(row, "spent")?,
        held: money(row, "held")?,
    })
}

pub(crate) fn call(row: &PgRow) -> Result<Call, LedgerError> {
    let input: Option<i64> = value(row, "input_tokens")?;
    let usage = if let Some(input) = input {
        Some(TokenUsage {
            input: u64::try_from(input).map_err(|_| Cause::Decode)?,
            output: unsigned(row, "output_tokens")?,
            cache_write: unsigned(row, "cache_write_tokens")?,
            cache_write_1h: unsigned(row, "cache_write_1h_tokens")?,
            cache_read: unsigned(row, "cache_read_tokens")?,
        })
    } else {
        None
    };
    let charge: Option<i64> = value(row, "charged")?;
    let original: Option<i64> = value(row, "original_charge")?;
    let max_tokens: Option<i32> = value(row, "max_tokens")?;
    let stop: Option<&str> = value(row, "stop")?;
    let code: Option<&str> = value(row, "code")?;
    Ok(Call {
        id: value(row, "id")?,
        principal: Principal::new(value(row, "principal_kind")?, value(row, "principal_id")?)
            .map_err(|_| Cause::Decode)?,
        caller_id: parsed(row, "caller_id", CallerId::new)?,
        capability: parsed(row, "capability", Capability::parse)?,
        tier: parsed(row, "tier", Tier::parse)?,
        requested: parsed(row, "requested", ModelClass::parse)?,
        route: ModelRoute {
            provider: parsed(row, "provider", Provider::parse)?,
            model: value(row, "model")?,
            served: parsed(row, "served", ModelClass::parse)?,
        },
        price_version: value(row, "price_version")?,
        label: value(row, "label")?,
        client: parsed(row, "client", Client::parse)?,
        state: parsed(row, "state", CallState::parse)?,
        reservation: money(row, "reservation")?,
        charged: charge
            .map(NanoUsd::new)
            .transpose()
            .map_err(|_| Cause::Decode)?,
        original_charge: original
            .map(NanoUsd::new)
            .transpose()
            .map_err(|_| Cause::Decode)?,
        max_tokens: max_tokens
            .map(u32::try_from)
            .transpose()
            .map_err(|_| Cause::Decode)?,
        usage,
        audio_bytes: unsigned(row, "audio_bytes")?,
        audio_seconds: unsigned(row, "audio_seconds")?,
        turns: u32::try_from(value::<i32>(row, "turns")?).map_err(|_| Cause::Decode)?,
        slices: u32::try_from(value::<i32>(row, "slices")?).map_err(|_| Cause::Decode)?,
        provider_request_id: value(row, "provider_request_id")?,
        stop: stop
            .map(Stop::parse)
            .transpose()
            .map_err(|_| Cause::Decode)?,
        code: code
            .map(StaticCode::parse)
            .transpose()
            .map_err(|_| Cause::Decode)?,
        created_at: value(row, "created_at")?,
        ended_at: value(row, "ended_at")?,
    })
}

pub(crate) fn unsigned(row: &PgRow, name: &str) -> Result<u64, LedgerError> {
    u64::try_from(value::<i64>(row, name)?).map_err(|_| Cause::Decode.into())
}

pub(crate) fn price(row: &PgRow, call: &Call) -> Result<ModelPrice, LedgerError> {
    let input: Option<i64> = value(row, "input_rate")?;
    let tokens = if let Some(input) = input {
        Some(TokenRates {
            input: NanoUsd::new(input).map_err(|_| Cause::Decode)?,
            output: money(row, "output_rate")?,
            cache_write: money(row, "cache_write_rate")?,
            cache_write_1h: money(row, "cache_write_1h_rate")?,
            cache_read: money(row, "cache_read_rate")?,
        })
    } else {
        None
    };
    let threshold: Option<i64> = value(row, "long_threshold")?;
    let long_prompt = if let Some(threshold) = threshold {
        Some((
            u64::try_from(threshold).map_err(|_| Cause::Decode)?,
            TokenRates {
                input: money(row, "long_input_rate")?,
                output: money(row, "long_output_rate")?,
                cache_write: money(row, "long_cache_write_rate")?,
                cache_write_1h: money(row, "long_cache_write_1h_rate")?,
                cache_read: money(row, "long_cache_read_rate")?,
            },
        ))
    } else {
        None
    };
    let audio: Option<i64> = value(row, "audio_rate")?;
    Ok(ModelPrice {
        provider: call.route.provider,
        model: call.route.model.clone(),
        tokens,
        long_prompt,
        audio_per_minute: audio
            .map(NanoUsd::new)
            .transpose()
            .map_err(|_| Cause::Decode)?,
        audio_billing_verified: false,
        source: value(row, "source")?,
        checked_at: value(row, "checked_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shared_budget_key_parses_back_to_its_pool_name() {
        let periods = [
            None,
            Some(Period::new(0, 1).unwrap()),
            Some(Period::month(1_794_700_800_000).unwrap()),
        ];
        for kind in BudgetKind::SHARED {
            for name in [
                "free",
                "",
                "7:fr:ee:ü:0",
                "people:day",
                "12",
                ":",
                "free-2",
                "ü",
            ] {
                for period in periods {
                    assert_eq!(
                        budget_owner(kind, &budget_key(kind, name, period)),
                        Some(name),
                        "{} {name:?} {period:?}",
                        kind.as_str()
                    );
                }
            }
        }
        assert_eq!(
            [
                "shared",
                "free_month:x:free:0",
                "free_month:9:free:0",
                "free_day:4:free:0"
            ]
            .map(|key| budget_owner(BudgetKind::FreeMonth, key)),
            [None, None, None, None]
        );
    }
}
