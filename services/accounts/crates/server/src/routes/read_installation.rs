use std::sync::Arc;

use actions::action::Action;
use actions::find_installation::FindInstallation;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use domain::caller::Caller;

use crate::ai_access::SentInstallation;
use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::InstallationOut;

pub async fn read_installation(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    headers: HeaderMap,
) -> Result<Json<InstallationOut>, ApiError> {
    let refused = |code| {
        let sentence = "Anonymous AI access is unavailable.";
        ApiError::refused(StatusCode::UNAUTHORIZED, code, sentence)
    };
    match visitor.0 {
        Caller::Anonymous | Caller::SignedIn(_) => {}
        Caller::Lapsed | Caller::Refused => return Err(refused("unauthenticated")),
    }
    let SentInstallation::One(credential) = SentInstallation::new(&headers) else {
        return Err(refused("invalid_installation"));
    };

    let installation = FindInstallation::new(app.workbench.clone()).run(&credential).await?;
    let installation = installation.ok_or(refused("invalid_installation"))?;

    Ok(Json(InstallationOut::from(&installation)))
}
