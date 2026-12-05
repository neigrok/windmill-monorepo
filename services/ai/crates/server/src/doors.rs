pub mod internal;
pub mod public;

use crate::{
    Service, config::BODY_DEADLINE, guards::Intake, ledger::ledger_ready, pass::PassRefusal,
    refusals::Refusal, wire::HealthResponse,
};
use ai_domain::StaticCode;
use axum::{
    Json,
    body::Bytes,
    extract::{MatchedPath, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::MethodRouter,
};
use futures_util::StreamExt;
use std::{sync::Arc, time::Instant};

#[derive(Clone, Copy)]
pub enum Logged {
    Ready,
    Read,
    Upload(&'static str),
    InternalWrite(&'static str),
}

impl Logged {
    pub fn on(self, route: MethodRouter<Arc<Service>>) -> MethodRouter<Arc<Service>> {
        route.layer(middleware::map_response(
            move |mut response: Response| async move {
                response.extensions_mut().insert(self);
                response
            },
        ))
    }
}

#[derive(Clone, Copy)]
pub struct WriteOutcome(pub &'static str);

#[derive(Clone)]
pub struct RefusalLine {
    pub operation: &'static str,
    pub code: &'static str,
    pub reason: Option<&'static str>,
    pub ceiling: Option<&'static str>,
    pub client: &'static str,
    pub tier: Option<&'static str>,
    pub refusal: Option<ai_providers::RefusalReason>,
    pub provider_request_id: Option<String>,
    pub count_door: Option<&'static str>,
}

pub async fn request_log(
    State(service): State<Arc<Service>>,
    request: Request,
    next: Next,
) -> Response {
    let start = Instant::now();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or("unmatched", MatchedPath::as_str)
        .to_owned();
    let label = service
        .policy
        .tiers
        .label(&query(&request, "label").unwrap_or_default());
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store, no-transform"),
    );
    let duration_ms = start.elapsed().as_millis() as u64;
    let extensions = response.extensions();
    let refused = extensions.get::<Refusal>().map(|refusal| refusal.as_str());
    match (extensions.get::<Logged>(), extensions.get::<RefusalLine>()) {
        (Some(Logged::Upload(operation)), _) => {
            tracing::info!(
                operation,
                product = "ai",
                door = "public",
                outcome = refused.unwrap_or(StaticCode::Ok.as_str()),
                duration_ms,
                "write"
            );
        }
        (Some(Logged::InternalWrite(operation)), _) => {
            let outcome = extensions
                .get::<WriteOutcome>()
                .map(|written| written.0)
                .or(refused)
                .unwrap_or(StaticCode::InvalidRequest.as_str());
            tracing::info!(
                operation,
                product = "ai",
                door = "internal",
                outcome,
                duration_ms,
                "write"
            );
        }
        (_, Some(line)) => {
            tracing::info!(
                operation = line.operation,
                product = "ai",
                door = "public",
                code = line.code,
                reason = line.reason,
                ceiling = line.ceiling,
                client = line.client,
                tier = line.tier,
                refusal = line.refusal.map(ai_providers::RefusalReason::as_str),
                provider_request_id = line.provider_request_id.as_deref(),
                count_door = line.count_door,
                label,
                environment = service.config.environment.label(),
                duration_ms,
                "refused"
            );
        }
        (Some(Logged::Read), None) if response.status().is_success() => {
            tracing::info!(
                operation = "request.read",
                route,
                duration_ms,
                status = response.status().as_u16(),
                "read"
            );
        }
        (Some(Logged::Ready), None) if response.status().is_success() => {
            tracing::debug!(operation = "health.read", duration_ms, "ready");
        }
        _ => {}
    }
    response
}

pub async fn health(State(service): State<Arc<Service>>) -> Response {
    if !ledger_ready(&service.ledger).await {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(HealthResponse {
                status: "unavailable",
            }),
        )
            .into_response();
    }
    Json(HealthResponse { status: "ready" }).into_response()
}

pub fn bearer(headers: &HeaderMap) -> Result<Option<&str>, PassRefusal> {
    let values: Vec<_> = headers.get_all(header::AUTHORIZATION).iter().collect();
    if values.len() > 1 {
        return Err(PassRefusal::Malformed);
    }
    match values.first() {
        None => Ok(None),
        Some(value) => value
            .to_str()
            .ok()
            .and_then(|value| value.strip_prefix("Bearer "))
            .filter(|value| !value.is_empty())
            .map(Some)
            .ok_or(PassRefusal::Signature),
    }
}

pub async fn body(
    request: Request,
    limit: usize,
    mut intake: Option<&mut Intake>,
) -> Result<Bytes, StaticCode> {
    let declared = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_some_and(|length| length > limit as u64) {
        return Err(StaticCode::TooLarge);
    }
    let read = async {
        let mut frames = request.into_body().into_data_stream();
        let mut bytes = Vec::new();
        while let Some(frame) = frames.next().await {
            let frame = frame.map_err(|_| StaticCode::BodyBroken)?;
            if bytes.len() + frame.len() > limit {
                return Err(StaticCode::TooLarge);
            }
            if let Some(intake) = intake.as_mut() {
                intake.take(frame.len())?;
            }
            bytes.extend_from_slice(&frame);
        }
        Ok(Bytes::from(bytes))
    };
    tokio::time::timeout(BODY_DEADLINE, read)
        .await
        .unwrap_or(Err(StaticCode::InvalidRequest))
}

pub fn query(request: &Request, name: &str) -> Option<String> {
    url::form_urlencoded::parse(request.uri().query().unwrap_or("").as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}
