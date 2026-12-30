use std::sync::Arc;

use actions::action::Action;
use actions::record_app_events::{RecordAppEvents, RecordOutcome};
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use domain::telemetry::{EventBatch, Platform, SessionKey};

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{EventBatchIn, EventsAcceptedOut};

// What an app tells of its use. An event that is none is left out, and the others stay.
pub async fn record_events(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    body: Bytes,
) -> Result<(StatusCode, Json<EventsAcceptedOut>), ApiError> {
    let refused = |sentence| ApiError::uncoded(StatusCode::BAD_REQUEST, sentence);
    let shape = || refused("a beacon batch is {sessionKey, events: [...]}");
    let sent: EventBatchIn = serde_json::from_slice(&body).map_err(|_| shape())?;
    let session = SessionKey::parse(&sent.session_key).ok_or_else(shape)?;
    if session.is_ours() {
        return Err(refused("this session key is the server's own"));
    }
    let platform = match &sent.platform {
        None => None,
        Some(name) => {
            let platform = name.as_str().and_then(Platform::parse);
            Some(platform.ok_or(refused("platform must be android, ios, or web"))?)
        }
    };

    let account = visitor.account_if_any()?;
    let events = sent.events.into_iter().filter_map(|event| event.event(platform));
    let batch = EventBatch::new(
        session,
        account,
        events.take(EventBatch::MOST_EVENTS).collect(),
    );
    let accepted = EventsAcceptedOut {
        accepted: batch.events().len(),
    };
    if batch.events().is_empty() {
        return Ok((StatusCode::ACCEPTED, Json(accepted)));
    }

    match RecordAppEvents::new(app.workbench.clone()).run(&batch).await? {
        RecordOutcome::Recorded => {}
        RecordOutcome::TooMany => {
            let sentence = "this session has beaconed enough for today";
            return Err(ApiError::uncoded(StatusCode::TOO_MANY_REQUESTS, sentence));
        }
    }
    if let Some(teller) = &app.event_teller {
        teller.tell_later(&batch);
    }
    Ok((StatusCode::ACCEPTED, Json(accepted)))
}
