use crate::{
    Service,
    config::*,
    doors::{RefusalLine, bearer, body, query},
    ledger::{database, lifecycle, prepare},
    pass::PassRefusal,
    refusals::Refusal,
    results::{LastMessage, ResultEntry},
    telemetry::{self, LedgerOperation},
    wire::{self, AllowanceResponse, StatusResponse},
};
use ai_domain::*;
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Request, State},
    http::{HeaderMap, header},
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
};
use futures_util::stream;
use std::{convert::Infallible, sync::Arc};

const ALLOWANCE_READ: &str = "allowance.read";
const CALL_READ: &str = "call.read";
const CALL_RESULT: &str = "call.result";

pub fn authenticate(service: &Service, headers: &HeaderMap) -> Result<Identity, PassRefusal> {
    let token = bearer(headers).inspect_err(|refusal| {
        service.refusal_counts.count(*refusal, None);
    })?;
    authenticate_token(service, token)
}

pub fn authenticate_token(service: &Service, token: Option<&str>) -> Result<Identity, PassRefusal> {
    let claims = service
        .config
        .verifier
        .verify(token, service.now())
        .inspect_err(|refusal| {
            service.refusal_counts.count(*refusal, None);
        })?;
    Ok(wire::identity(claims))
}

pub async fn reject(
    service: &Service,
    identity: &Identity,
    code: StaticCode,
    operation: &'static str,
) -> Response {
    let counted = service.refusal_counts.count_code(code);
    if code == StaticCode::BackgroundHour {
        telemetry::report_background_hour();
    }
    let allowance = if code.answers_allowance() {
        database(
            LedgerOperation::Allowance,
            service.ledger.allowance(identity, service.now()),
        )
        .await
        .ok()
    } else {
        None
    };
    let mut response =
        Refusal::Code(code.wire()).answer(allowance.as_ref().and_then(AllowanceResponse::new));
    if !counted {
        response.extensions_mut().insert(RefusalLine {
            operation,
            code: code.wire().as_str(),
            reason: code.reason(),
            ceiling: code.ceiling(),
            client: identity.client.as_str(),
            tier: allowance.map(|value| value.tier.as_str()),
            refusal: None,
            provider_request_id: None,
            count_door: None,
        });
    }
    response
}

pub async fn arriving_body(
    service: &Service,
    identity: &Identity,
    request: Request,
    limit: usize,
) -> Result<Bytes, StaticCode> {
    let mut intake = service.arrivals.intake(identity);
    tokio::select! {
        bytes = body(request, limit, Some(&mut intake)) => bytes,
        () = service.drain.cancelled() => Err(StaticCode::Draining),
    }
}

pub async fn allowance(State(service): State<Arc<Service>>, request: Request) -> Response {
    let identity = match authenticate(&service, request.headers()) {
        Ok(value) => value,
        Err(refusal) => return refusal.into_response(),
    };
    if !service.rates.allow_read(&identity) {
        return reject(&service, &identity, StaticCode::RateLimited, ALLOWANCE_READ).await;
    }
    if let Err(code) = prepare(&service, &identity).await {
        return reject(&service, &identity, code, ALLOWANCE_READ).await;
    }
    match database(
        LedgerOperation::Allowance,
        service.ledger.allowance(&identity, service.now()),
    )
    .await
    {
        Ok(value) => match AllowanceResponse::new(&value) {
            Some(body) => Json(body).into_response(),
            None => {
                reject(
                    &service,
                    &identity,
                    StaticCode::InvalidRequest,
                    ALLOWANCE_READ,
                )
                .await
            }
        },
        Err(code) => reject(&service, &identity, code, ALLOWANCE_READ).await,
    }
}

pub async fn status(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let identity = match authenticate(&service, request.headers()) {
        Ok(value) => value,
        Err(refusal) => return refusal.into_response(),
    };
    if !service.rates.allow_read(&identity) {
        return reject(&service, &identity, StaticCode::RateLimited, CALL_READ).await;
    }
    if let Err(code) = prepare(&service, &identity).await {
        return reject(&service, &identity, code, CALL_READ).await;
    }
    let caller = match CallerId::new(id) {
        Ok(value) => value,
        Err(code) => return reject(&service, &identity, code, CALL_READ).await,
    };
    match database(
        LedgerOperation::Lookup,
        service.ledger.lookup(&identity.principal, &caller),
    )
    .await
    {
        Ok(Some(call)) => Json(StatusResponse::new(&call)).into_response(),
        Ok(None) => reject(&service, &identity, StaticCode::CallUnknown, CALL_READ).await,
        Err(code) => reject(&service, &identity, code, CALL_READ).await,
    }
}

pub async fn result(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let identity = match authenticate(&service, request.headers()) {
        Ok(value) => value,
        Err(refusal) => return refusal.into_response(),
    };
    if !service.rates.allow_read(&identity) {
        return reject(&service, &identity, StaticCode::RateLimited, CALL_RESULT).await;
    }
    if let Err(code) = prepare(&service, &identity).await {
        return reject(&service, &identity, code, CALL_RESULT).await;
    }
    let caller = match CallerId::new(id) {
        Ok(value) => value,
        Err(code) => return reject(&service, &identity, code, CALL_RESULT).await,
    };
    let after = match query(&request, "after")
        .map(|v| v.parse::<u64>())
        .transpose()
    {
        Ok(value) => value.unwrap_or(0),
        Err(_) => {
            return reject(&service, &identity, StaticCode::InvalidRequest, CALL_RESULT).await;
        }
    };
    let _lifecycle = match lifecycle(&service).await {
        Ok(guard) => guard,
        Err(code) => return reject(&service, &identity, code, CALL_RESULT).await,
    };
    match database(
        LedgerOperation::Lookup,
        service.ledger.lookup(&identity.principal, &caller),
    )
    .await
    {
        Ok(Some(call)) => existing_result(&service, &identity, &call, after).await,
        Ok(None) => reject(&service, &identity, StaticCode::CallUnknown, CALL_RESULT).await,
        Err(code) => reject(&service, &identity, code, CALL_RESULT).await,
    }
}

pub async fn existing_result(
    service: &Service,
    identity: &Identity,
    call: &Call,
    after: u64,
) -> Response {
    if call.capability == Capability::Transcription && call.state.is_open() {
        return reject(service, identity, StaticCode::Conflict, CALL_RESULT).await;
    }
    let Some(entry) = service.results.get(&call.id.to_string()) else {
        if call.state == CallState::Reserved {
            return reject(
                service,
                identity,
                StaticCode::AccountingUnavailable,
                CALL_RESULT,
            )
            .await;
        }
        return reject(service, identity, StaticCode::ResultGone, CALL_RESULT).await;
    };
    if entry.transcription {
        return match entry.last() {
            LastMessage::Stored(data) => {
                ([(header::CONTENT_TYPE, "application/json")], data).into_response()
            }
            LastMessage::Pending => {
                reject(service, identity, StaticCode::Conflict, CALL_RESULT).await
            }
            LastMessage::Gone => {
                reject(service, identity, StaticCode::ResultGone, CALL_RESULT).await
            }
        };
    }
    event_stream(entry, after)
}

pub fn event_stream(entry: Arc<ResultEntry>, after: u64) -> Response {
    let reader = entry.attach();
    let events = stream::unfold(
        (entry, after, reader),
        |(entry, mut after, reader)| async move {
            loop {
                let notified = entry.changed.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                let (event, done) = entry.next(after, reader);
                if let Some(event) = event {
                    after = event.id;
                    return Some((
                        Ok::<_, Infallible>(
                            Event::default()
                                .id(event.id.to_string())
                                .event(event.name)
                                .data(event.data),
                        ),
                        (entry.clone(), after, reader),
                    ));
                }
                if done {
                    return None;
                }
                notified.await;
            }
        },
    );
    Sse::new(events)
        .keep_alive(KeepAlive::new().interval(HEARTBEAT).text("heartbeat"))
        .into_response()
}
