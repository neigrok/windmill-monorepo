use std::sync::Arc;

use actions::action::Action;
use actions::bind_installation::{BindInstallation, BindOutcome, SignedInInstallation};
use actions::find_installation::FindInstallation;
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};

use crate::ai_access::SentInstallation;
use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{InstallationOut, NothingIn};

pub async fn bind_installation(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<InstallationOut>, ApiError> {
    let refused =
        |status, code| ApiError::refused(status, code, "Anonymous AI access could not be linked.");
    let nobody = refused(StatusCode::UNAUTHORIZED, "unauthenticated");
    let account = visitor.0.signed_in().ok_or(nobody)?.account().id();
    let SentInstallation::One(credential) = SentInstallation::new(&headers) else {
        return Err(refused(StatusCode::UNAUTHORIZED, "invalid_installation"));
    };

    let signed_in = SignedInInstallation {
        credential,
        account,
    };
    if !NothingIn::is_sent(&body) {
        let find = FindInstallation::new(app.workbench.clone()).run(&signed_in.credential).await?;
        find.ok_or(refused(StatusCode::UNAUTHORIZED, "invalid_installation"))?;
        return Err(refused(StatusCode::BAD_REQUEST, "invalid_request"));
    }
    match BindInstallation::new(app.workbench.clone()).run(&signed_in).await? {
        BindOutcome::Bound => {}
        BindOutcome::Anothers => return Err(refused(StatusCode::CONFLICT, "installation_bound")),
        BindOutcome::Unknown => {
            return Err(refused(StatusCode::UNAUTHORIZED, "invalid_installation"));
        }
    }

    Ok(Json(InstallationOut::bound(app.workbench.clock.now())))
}
