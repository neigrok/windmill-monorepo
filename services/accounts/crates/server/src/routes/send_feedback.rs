use std::sync::Arc;

use actions::action::Action;
use actions::record_feedback::RecordFeedback;
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use domain::feedback::Feedback;
use domain::telemetry::SessionKey;
use serde_json::{Map, Value};

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::FeedbackSentOut;

// What stands beside the message is left out where it is no text, and never keeps the message from us.
pub async fn send_feedback(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    body: Bytes,
) -> Result<(StatusCode, Json<FeedbackSentOut>), ApiError> {
    let refused = |sentence| ApiError::uncoded(StatusCode::BAD_REQUEST, sentence);
    let sent: Map<String, Value> = serde_json::from_slice(&body)
        .map_err(|_| refused("feedback is {message, email?, context?}"))?;
    let text = |field: &str| sent.get(field).and_then(Value::as_str);
    let message = text("message").ok_or(refused("message is required"))?;

    let account = visitor.account_if_any()?;
    let session = text("sessionKey").and_then(SessionKey::parse);
    let feedback = Feedback::new(session, account, message, text("email"), text("context"));
    let feedback = feedback.ok_or(ApiError::too_long(Feedback::most_bytes(text("context"))))?;
    RecordFeedback::new(app.workbench.clone()).run(&feedback).await?;

    // Never the context itself, which may name a page of somebody's.
    let context = match feedback.context() {
        Some("roadmap-report") => "roadmap-report",
        Some("coach-answer") => "coach-answer",
        Some(_) | None => "other",
    };
    let operation = App::NAME.operation("feedback");
    tracing::info!(operation, outcome = "kept", context);

    Ok((StatusCode::ACCEPTED, Json(FeedbackSentOut { ok: true })))
}
