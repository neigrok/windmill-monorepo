use crate::{
    Service,
    admission::{self, ActiveCall, Admitted, Arrived},
    config::*,
    doors::{
        RefusalLine,
        public::{arriving_body, authenticate, event_stream, existing_result, reject},
        query,
    },
    guards::rate_key,
    ledger::{database, dispatch, settle},
    principal_key,
    results::{ResultEntry, ResultProducer},
    telemetry::{self, Failure, LedgerOperation},
    wire::{
        AllowanceResponse, TextDeltaResponse, TextEndedResponse, TextFailedResponse,
        TextStartedResponse, ToolCallResponse,
    },
};
use ai_domain::*;
use ai_providers::{
    AnswerBound, Anthropic, Certainty, CountSource, FailureCode, PreparedText, ProviderFailure,
    TextClass, TextEvent, TextRequest,
};
use axum::{
    extract::{Path, Request, State},
    response::{IntoResponse, Response},
};
use std::{sync::Arc, time::Instant};
use tokio::sync::{OwnedSemaphorePermit, oneshot};

const CALL_TEXT: &str = "call.text";

pub async fn serve(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let mut counted = None;
    let mut response = start(service, id, request, &mut counted).await;
    if let Some(line) = response.extensions_mut().get_mut::<RefusalLine>() {
        line.count_door = counted.and_then(CountSource::label);
    }
    response
}

async fn start(
    service: Arc<Service>,
    id: String,
    request: Request,
    counted: &mut Option<CountSource>,
) -> Response {
    let identity = match authenticate(&service, request.headers()) {
        Ok(value) => value,
        Err(refusal) => return refusal.into_response(),
    };
    let candidate = match admission::arrive(&service, &identity, id, Capability::Text).await {
        Ok(Arrived::New(candidate)) => candidate,
        Ok(Arrived::Repeat(call)) => return existing_result(&service, &identity, &call, 0).await,
        Err(code) => return reject(&service, &identity, code, CALL_TEXT).await,
    };
    let label = service
        .policy
        .tiers
        .label(&query(&request, "label").unwrap_or_default());
    let bytes = match arriving_body(&service, &identity, request, MAX_TEXT_BODY).await {
        Ok(bytes) => bytes,
        Err(code) => return reject(&service, &identity, code, CALL_TEXT).await,
    };
    let mut request = match TextRequest::parse(&bytes) {
        Ok(request) => request,
        Err(_) => {
            return reject(&service, &identity, StaticCode::InvalidRequest, CALL_TEXT).await;
        }
    };
    drop(bytes);
    if let Err(code) = service.pictures.resolve(
        &principal_key(&identity.principal),
        &mut request,
        Instant::now(),
    ) {
        return reject(&service, &identity, code, CALL_TEXT).await;
    }
    request.output.max_tokens = request.output.max_tokens.min(candidate.rule.output_ceiling);
    let requested = match request.model {
        TextClass::Large => ModelClass::Large,
        TextClass::Medium => ModelClass::Medium,
        TextClass::Small => ModelClass::Small,
    };
    let route = match service
        .policy
        .tiers
        .route(candidate.allowance.tier, requested)
    {
        Ok(route) => route,
        Err(code) => return reject(&service, &identity, code, CALL_TEXT).await,
    };
    let Some(adapter) = service.text.clone() else {
        return reject(
            &service,
            &identity,
            StaticCode::ProviderUnavailable,
            CALL_TEXT,
        )
        .await;
    };
    let Some(profile) = service
        .policy
        .profiles
        .iter()
        .find(|profile| profile.model == route.model)
    else {
        return reject(&service, &identity, StaticCode::InvalidRequest, CALL_TEXT).await;
    };
    let prepared = match adapter.prepare(request, profile) {
        Ok(value) => value,
        Err(_) => {
            return reject(&service, &identity, StaticCode::InvalidRequest, CALL_TEXT).await;
        }
    };
    let count = match adapter.count(&prepared, &rate_key(&identity)).await {
        Ok(count) => count,
        Err(failure) => {
            if failure.key_account_fault {
                telemetry::report_failure(Failure::ProviderCount, "provider_credentials", None);
            }
            let code = match failure.code {
                FailureCode::ProviderRejected => StaticCode::ProviderRejected,
                FailureCode::ProviderUnavailable => StaticCode::ProviderUnavailable,
                FailureCode::ProviderFailed => StaticCode::ProviderFailed,
            };
            let mut response = reject(&service, &identity, code, CALL_TEXT).await;
            if let Some(line) = response.extensions_mut().get_mut::<RefusalLine>() {
                line.refusal = failure.refusal;
                line.provider_request_id = failure.request_id;
            }
            return response;
        }
    };
    *counted = Some(count.source);
    let reservation = Reservation::Text(TextBudget {
        input_tokens: count.input_tokens,
        max_tokens: prepared.max_tokens(),
        min_tokens: Some(prepared.min_tokens()),
        cache: prepared.cache(),
    });
    if let Err(code) = admission::fuse(&service, route.provider).await {
        return reject(&service, &identity, code, CALL_TEXT).await;
    }
    if service.drain.is_cancelled() {
        return reject(&service, &identity, StaticCode::Draining, CALL_TEXT).await;
    }
    let kept = |max_tokens: u32| AnswerBound::new(max_tokens).content;
    let Ok(mut answer) = service.answers.clone().try_acquire_many_owned(
        u32::try_from(kept(prepared.max_tokens()))
            .expect("an answer's kept bound is at most MAX_PROVIDER_RESPONSE"),
    ) else {
        return reject(&service, &identity, StaticCode::AnswersFull, CALL_TEXT).await;
    };
    let admitted = match admission::admit(&service, candidate, label, requested, route, reservation)
        .await
    {
        Ok(Admitted::New(admitted)) => admitted,
        Ok(Admitted::Repeat(call)) => return existing_result(&service, &identity, &call, 0).await,
        Err(
            StaticCode::SubjectExhausted
            | StaticCode::FreeMonthExhausted
            | StaticCode::FreeDayExhausted
            | StaticCode::BackgroundExhausted,
        ) if matches!(count.source, CountSource::Fallback(_)) => {
            return reject(
                &service,
                &identity,
                StaticCode::ProviderUnavailable,
                CALL_TEXT,
            )
            .await;
        }
        Err(code) => return reject(&service, &identity, code, CALL_TEXT).await,
    };
    let unused = answer
        .num_permits()
        .saturating_sub(kept(admitted.call.max_tokens.unwrap_or(1)));
    drop(answer.split(unused));
    let (ready, started) = oneshot::channel();
    let entry = admitted.entry.clone();
    let task = TextCall {
        producer: entry.producer(),
        identity: identity.clone(),
        call: admitted.call,
        prepared,
        entry: admitted.entry,
        active: admitted.active,
        answer,
        count_door: count.source.label(),
    };
    let task_service = service.clone();
    tokio::spawn(async move {
        respond(task_service, adapter, task, ready).await;
    });
    match started.await {
        Ok(Ok(())) => event_stream(entry, 0),
        Ok(Err(code)) => reject(&service, &identity, code, CALL_TEXT).await,
        Err(_) => {
            reject(
                &service,
                &identity,
                StaticCode::AccountingUnavailable,
                CALL_TEXT,
            )
            .await
        }
    }
}

struct TextCall {
    producer: ResultProducer,
    identity: Identity,
    call: Call,
    prepared: PreparedText,
    entry: Arc<ResultEntry>,
    active: ActiveCall,
    answer: OwnedSemaphorePermit,
    count_door: Option<&'static str>,
}

async fn respond(
    service: Arc<Service>,
    adapter: Arc<Anthropic>,
    task: TextCall,
    ready: oneshot::Sender<Result<(), StaticCode>>,
) {
    let TextCall {
        producer: _producer,
        identity,
        call,
        prepared,
        entry,
        active,
        answer: _answer,
        count_door,
    } = task;
    let start = Instant::now();
    let max_tokens = call.max_tokens.unwrap_or(1);
    if let Err(code) = dispatch(&service, call.id).await {
        let settlement = Settlement {
            charge: Charge::Unconsumed,
            stop: None,
            code: Some(code.wire()),
            provider_request_id: None,
        };
        let charged = settle(
            service.clone(),
            call.clone(),
            settlement,
            active,
            telemetry::CallSignal {
                count_door,
                ..telemetry::CallSignal::new(CALL_TEXT, start)
            },
        )
        .await;
        service.results.push(
            &entry,
            "failed",
            TextFailedResponse {
                allowance: None,
                charged: charged.map(NanoUsd::usd),
                code: code.wire().as_str(),
            },
            true,
        );
        let _ = ready.send(Err(code));
        return;
    }
    let _ = ready.send(Ok(()));
    service
        .results
        .push(&entry, "started", TextStartedResponse::new(&call), false);
    let outcome = adapter
        .run(prepared, max_tokens, |event| match event {
            TextEvent::Text { delta } => {
                service
                    .results
                    .push(&entry, "text", TextDeltaResponse { delta }, false)
            }
            TextEvent::ToolCall { id, name, input } => service.results.push(
                &entry,
                "toolCall",
                ToolCallResponse { id, name, input },
                false,
            ),
        })
        .await;
    let usage = outcome.usage.map(|usage| TokenUsage {
        input: usage.input_tokens,
        output: usage.output_tokens,
        cache_write: usage.cache_creation_5m_input_tokens,
        cache_write_1h: usage.cache_creation_1h_input_tokens,
        cache_read: usage.cache_read_input_tokens,
    });
    let code = outcome.failure.as_ref().map(|failure| match failure.code {
        FailureCode::ProviderRejected => StaticCode::ProviderRejected,
        FailureCode::ProviderUnavailable => StaticCode::ProviderUnavailable,
        FailureCode::ProviderFailed => StaticCode::ProviderFailed,
    });
    let service_bound = outcome
        .failure
        .as_ref()
        .and_then(ProviderFailure::service_bound);
    if let Some(bound) = service_bound {
        telemetry::report_failure(Failure::ProviderText, bound, None);
    }
    service.provider_health.observe(
        call.route.provider,
        code.filter(|_| service_bound.is_none()),
        service.now(),
    );
    if outcome
        .failure
        .as_ref()
        .is_some_and(|failure| failure.key_account_fault)
    {
        telemetry::report_failure(Failure::ProviderText, "provider_credentials", None);
    }
    let charge = if let Some(usage) = usage {
        Charge::Usage(usage)
    } else if outcome
        .failure
        .as_ref()
        .is_some_and(|failure| failure.certainty == Certainty::Unconsumed)
    {
        Charge::Unconsumed
    } else {
        Charge::Assumed
    };
    let stop = outcome.stop.map(|stop| match stop {
        ai_providers::Stop::Completed => Stop::Completed,
        ai_providers::Stop::ToolCalls => Stop::ToolCalls,
        ai_providers::Stop::Truncated => Stop::Truncated,
        ai_providers::Stop::Declined => Stop::Declined,
    });
    let signal = telemetry::CallSignal {
        operation: CALL_TEXT,
        started: start,
        http_status: outcome.http_status,
        failure_kind: outcome.failure.as_ref().map(|failure| failure.kind),
        refusal: outcome.failure.as_ref().and_then(|failure| failure.refusal),
        tool_fault: outcome.failure.as_ref().and_then(|failure| failure.tool),
        stream_fault: outcome.failure.as_ref().and_then(|failure| failure.stream),
        usage,
        went_away: None,
        late_frames: None,
        count_door,
    };
    let charged = settle(
        service.clone(),
        call.clone(),
        Settlement {
            charge,
            stop,
            code,
            provider_request_id: outcome.request_id,
        },
        active,
        signal,
    )
    .await;
    let allowance = database(
        LedgerOperation::Allowance,
        service.ledger.allowance(&identity, service.now()),
    )
    .await
    .ok()
    .and_then(|value| AllowanceResponse::new(&value));
    if let Some(code) = code {
        service.results.push(
            &entry,
            "failed",
            TextFailedResponse {
                allowance,
                charged: charged.map(NanoUsd::usd),
                code: code.as_str(),
            },
            true,
        );
    } else {
        let ended = TextEndedResponse {
            stop: stop.map(Stop::as_str),
            message: outcome.message.as_ref(),
            charged: charged.map(NanoUsd::usd),
            allowance,
        };
        service.results.push(&entry, "ended", ended, true);
    }
}
