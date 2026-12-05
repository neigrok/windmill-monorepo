use crate::{
    Service,
    config::MAX_INTERNAL_BODY,
    doors::{WriteOutcome, bearer, body, query},
    ledger::database,
    pass::PassRefusal,
    refusals::Refusal,
    telemetry::{self, LedgerOperation},
    wire::{
        CallResponse, CallsResponse, CloseRequest, CorrectRequest, CorrectionResponse, FundRequest,
        GrantOutcomeResponse, PrincipalLedgerResponse, SharedLedgerResponse,
    },
};
use ai_domain::*;
use axum::{
    Extension, Json,
    extract::{Path, Request, State},
    http::HeaderMap,
    response::IntoResponse,
};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use subtle::ConstantTimeEq;

pub const GRANT_FUND: &str = "grant.fund";
pub const GRANT_CLOSE: &str = "grant.close";
pub const GRANT_REOPEN: &str = "grant.reopen";
pub const CALL_CORRECT: &str = "call.correct";

pub async fn fund(
    State(service): State<Arc<Service>>,
    Path(reference): Path<String>,
    request: Request,
) -> Result<impl IntoResponse, Refusal> {
    authorize(request.headers(), &service.config.funding_secret)?;
    let value: FundRequest = read_json(request).await?;
    let fund = Fund {
        reference,
        account_id: value.account_id,
        plan: Plan::parse(&value.plan)?,
        period: Period::new(value.period.start, value.period.end)?,
    };
    let outcome = database(
        LedgerOperation::Fund,
        service.ledger.fund(fund, service.now()),
    )
    .await?;
    Ok(granted(GRANT_FUND, outcome))
}

pub async fn close(
    State(service): State<Arc<Service>>,
    Path(reference): Path<String>,
    request: Request,
) -> Result<impl IntoResponse, Refusal> {
    authorize(request.headers(), &service.config.funding_secret)?;
    let value: CloseRequest = read_json(request).await?;
    let outcome = database(
        LedgerOperation::Close,
        service.ledger.close(&reference, value.closed_at),
    )
    .await?;
    Ok(granted(GRANT_CLOSE, outcome))
}

pub async fn reopen(
    State(service): State<Arc<Service>>,
    Path(reference): Path<String>,
    request: Request,
) -> Result<impl IntoResponse, Refusal> {
    authorize(request.headers(), &service.config.funding_secret)?;
    let outcome = database(LedgerOperation::Reopen, service.ledger.reopen(&reference)).await?;
    Ok(granted(GRANT_REOPEN, outcome))
}

pub async fn principal(
    State(service): State<Arc<Service>>,
    Path((kind, id)): Path<(String, String)>,
    request: Request,
) -> Result<Json<PrincipalLedgerResponse>, Refusal> {
    authorize(request.headers(), &service.config.operator_secret)?;
    let principal = Principal::new(&kind, id)?;
    let before = page_before(&request)?;
    let ledger = database(
        LedgerOperation::Principal,
        service.ledger.principal(&principal, service.now(), before),
    )
    .await?;
    Ok(Json(PrincipalLedgerResponse::new(ledger)))
}

pub async fn call(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    request: Request,
) -> Result<Json<CallResponse>, Refusal> {
    authorize(request.headers(), &service.config.operator_secret)?;
    let id = id.parse().map_err(|_| StaticCode::InvalidRequest)?;
    let call = database(LedgerOperation::Call, service.ledger.call(id))
        .await?
        .ok_or(StaticCode::CallUnknown)?;
    Ok(Json(CallResponse::new(&call)))
}

pub async fn calls(
    State(service): State<Arc<Service>>,
    request: Request,
) -> Result<Json<CallsResponse>, Refusal> {
    authorize(request.headers(), &service.config.operator_secret)?;
    let state = query(&request, "state")
        .map(|value| CallState::parse(&value))
        .transpose()?;
    let since = query(&request, "since")
        .map(|value| value.parse::<i64>())
        .transpose()
        .map_err(|_| StaticCode::InvalidRequest)?;
    let caller = query(&request, "callId").map(CallerId::new).transpose()?;
    let before = page_before(&request)?;
    let calls = database(
        LedgerOperation::Calls,
        service.ledger.calls(state, since, caller.as_ref(), before),
    )
    .await?;
    Ok(Json(CallsResponse::new(calls)))
}

pub async fn budgets(
    State(service): State<Arc<Service>>,
    request: Request,
) -> Result<Json<SharedLedgerResponse>, Refusal> {
    authorize(request.headers(), &service.config.operator_secret)?;
    let shared = database(
        LedgerOperation::Shared,
        service.ledger.shared(service.now()),
    )
    .await?;
    Ok(Json(SharedLedgerResponse::new(shared)))
}

pub async fn correct(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    request: Request,
) -> Result<impl IntoResponse, Refusal> {
    authorize(request.headers(), &service.config.operator_secret)?;
    let id = id.parse().map_err(|_| StaticCode::InvalidRequest)?;
    let value: CorrectRequest = read_json(request).await?;
    let cost = NanoUsd::from_usd(&value.charged)?;
    let correction = database(
        LedgerOperation::Correct,
        service.ledger.correct(id, cost, service.now()),
    )
    .await?;
    if correction.excess > NanoUsd::ZERO {
        telemetry::report_failure(LedgerOperation::Correct, "reservation_excess", None);
    }
    Ok((
        Extension(WriteOutcome(StaticCode::Ok.as_str())),
        Json(CorrectionResponse {
            charged: correction.charged.usd(),
            replay: correction.replay,
            state: correction.state.as_str(),
        }),
    ))
}

fn authorize(headers: &HeaderMap, secret: &str) -> Result<(), PassRefusal> {
    let Ok(Some(token)) = bearer(headers) else {
        return Err(PassRefusal::Signature);
    };
    if !bool::from(token.as_bytes().ct_eq(secret.as_bytes())) {
        return Err(PassRefusal::Signature);
    }
    Ok(())
}

async fn read_json<T: DeserializeOwned>(request: Request) -> Result<T, StaticCode> {
    let bytes = body(request, MAX_INTERNAL_BODY, None).await?;
    serde_json::from_slice(&bytes).map_err(|_| StaticCode::InvalidRequest)
}

fn page_before(request: &Request) -> Result<Option<i64>, StaticCode> {
    match query(request, "before")
        .map(|value| value.parse::<i64>())
        .transpose()
    {
        Ok(before) if before.is_none_or(|id| id > 0) => Ok(before),
        _ => Err(StaticCode::InvalidRequest),
    }
}

fn granted(
    operation: &'static str,
    outcome: GrantOutcome,
) -> (Extension<WriteOutcome>, Json<GrantOutcomeResponse>) {
    if outcome == GrantOutcome::Conflict {
        sentry::capture_message(operation, sentry::Level::Warning);
    }
    (
        Extension(WriteOutcome(outcome.as_str())),
        Json(GrantOutcomeResponse {
            outcome: outcome.answer(),
        }),
    )
}
