use crate::{
    Service,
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
    extract::{FromRequestParts, MatchedPath, Path, Request, State},
    http::{HeaderMap, Method, request::Parts},
    response::IntoResponse,
};
use serde::de::DeserializeOwned;
use std::{collections::HashSet, sync::Arc};
use subtle::ConstantTimeEq;

pub const GRANT_FUND: &str = "grant.fund";
pub const GRANT_CLOSE: &str = "grant.close";
pub const GRANT_REOPEN: &str = "grant.reopen";
pub const CALL_CORRECT: &str = "call.correct";
pub const BUDGETS: &str = "/internal/v1/budgets";
const MAX_INTERNAL_BODY: usize = 64 * 1024;

pub struct Secrets {
    funding: String,
    operator: String,
    reader: Option<String>,
}

impl Secrets {
    pub fn new(
        funding: String,
        operator: String,
        reader: Option<String>,
    ) -> Result<Self, &'static str> {
        let given: Vec<&String> = [Some(&funding), Some(&operator), reader.as_ref()]
            .into_iter()
            .flatten()
            .collect();
        let distinct: HashSet<&String> = given.iter().copied().collect();
        if given.iter().any(|secret| secret.len() < 32) || distinct.len() < given.len() {
            return Err("AI_INTERNAL_SECRETS");
        }
        Ok(Self {
            funding,
            operator,
            reader,
        })
    }
}

pub struct Funder;

pub struct Operator;

pub struct BudgetsReader;

impl FromRequestParts<Arc<Service>> for Funder {
    type Rejection = PassRefusal;

    async fn from_request_parts(
        parts: &mut Parts,
        service: &Arc<Service>,
    ) -> Result<Self, PassRefusal> {
        presents(&parts.headers, &service.config.secrets.funding)
            .then_some(Self)
            .ok_or(PassRefusal::Signature)
    }
}

impl FromRequestParts<Arc<Service>> for Operator {
    type Rejection = PassRefusal;

    async fn from_request_parts(
        parts: &mut Parts,
        service: &Arc<Service>,
    ) -> Result<Self, PassRefusal> {
        presents(&parts.headers, &service.config.secrets.operator)
            .then_some(Self)
            .ok_or(PassRefusal::Signature)
    }
}

impl FromRequestParts<Arc<Service>> for BudgetsReader {
    type Rejection = PassRefusal;

    async fn from_request_parts(
        parts: &mut Parts,
        service: &Arc<Service>,
    ) -> Result<Self, PassRefusal> {
        let secrets = &service.config.secrets;
        let budgets_door = parts.method == Method::GET
            && parts
                .extensions
                .get::<MatchedPath>()
                .is_some_and(|route| route.as_str() == BUDGETS);
        let reader = budgets_door
            && secrets
                .reader
                .as_deref()
                .is_some_and(|secret| presents(&parts.headers, secret));
        (reader || presents(&parts.headers, &secrets.operator))
            .then_some(Self)
            .ok_or(PassRefusal::Signature)
    }
}

pub async fn fund(
    _: Funder,
    State(service): State<Arc<Service>>,
    Path(reference): Path<String>,
    request: Request,
) -> Result<impl IntoResponse, Refusal> {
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
    _: Funder,
    State(service): State<Arc<Service>>,
    Path(reference): Path<String>,
    request: Request,
) -> Result<impl IntoResponse, Refusal> {
    let value: CloseRequest = read_json(request).await?;
    let outcome = database(
        LedgerOperation::Close,
        service.ledger.close(&reference, value.closed_at),
    )
    .await?;
    Ok(granted(GRANT_CLOSE, outcome))
}

pub async fn reopen(
    _: Funder,
    State(service): State<Arc<Service>>,
    Path(reference): Path<String>,
) -> Result<impl IntoResponse, Refusal> {
    let outcome = database(LedgerOperation::Reopen, service.ledger.reopen(&reference)).await?;
    Ok(granted(GRANT_REOPEN, outcome))
}

pub async fn principal(
    _: Operator,
    State(service): State<Arc<Service>>,
    Path((kind, id)): Path<(String, String)>,
    request: Request,
) -> Result<Json<PrincipalLedgerResponse>, Refusal> {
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
    _: Operator,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> Result<Json<CallResponse>, Refusal> {
    let id = id.parse().map_err(|_| StaticCode::InvalidRequest)?;
    let call = database(LedgerOperation::Call, service.ledger.call(id))
        .await?
        .ok_or(StaticCode::CallUnknown)?;
    Ok(Json(CallResponse::new(&call)))
}

pub async fn calls(
    _: Operator,
    State(service): State<Arc<Service>>,
    request: Request,
) -> Result<Json<CallsResponse>, Refusal> {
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
    _: BudgetsReader,
    State(service): State<Arc<Service>>,
) -> Result<Json<SharedLedgerResponse>, Refusal> {
    let shared = database(
        LedgerOperation::Shared,
        service.ledger.shared(service.now()),
    )
    .await?;
    Ok(Json(SharedLedgerResponse::new(shared)))
}

pub async fn correct(
    _: Operator,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    request: Request,
) -> Result<impl IntoResponse, Refusal> {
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

fn presents(headers: &HeaderMap, secret: &str) -> bool {
    matches!(bearer(headers), Ok(Some(token)) if bool::from(token.as_bytes().ct_eq(secret.as_bytes())))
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
