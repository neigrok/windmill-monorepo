use std::sync::Arc;

use actions::action::Action;
use actions::list_sessions::ListSessions;
use axum::Json;
use axum::extract::State;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{SessionOut, SessionsOut};

pub async fn list_sessions(
    State(app): State<Arc<App>>,
    visitor: Visitor,
) -> Result<Json<SessionsOut>, ApiError> {
    let signed_in = visitor.signed_in("sign in to see your devices")?;
    let current = signed_in.session().id();
    let sessions = ListSessions::new(app.workbench.clone()).run(&signed_in.account().id()).await?;

    Ok(Json(SessionsOut {
        sessions: sessions.iter().map(|session| SessionOut::new(session, current)).collect(),
    }))
}
