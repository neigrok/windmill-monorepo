use std::sync::Arc;

use actions::action::Action;
use actions::find_installation::FindInstallation;
use actions::issue_installation::IssueInstallation;
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use domain::caller::Caller;
use domain::installation::NetworkUse;

use crate::ai_access::SentInstallation;
use crate::app::App;
use crate::caller::{Client, Visitor};
use crate::errors::ApiError;
use crate::schemas::{InstallationOut, NothingIn};

const REFUSED: &str = "Anonymous AI access could not be started.";

// An app asks once, before anyone has signed in on it.
pub async fn issue_installation(
    State(app): State<Arc<App>>,
    Client(client): Client,
    visitor: Visitor,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<InstallationOut>), ApiError> {
    let refused = |status, code| ApiError::refused(status, code, REFUSED);
    let is_signed_in = match visitor.0 {
        Caller::Anonymous => false,
        Caller::SignedIn(_) => true,
        Caller::Lapsed | Caller::Refused => {
            return Err(refused(StatusCode::UNAUTHORIZED, "unauthenticated"));
        }
    };
    let unknown = refused(StatusCode::UNAUTHORIZED, "invalid_installation");
    let has_installation = match SentInstallation::new(&headers) {
        SentInstallation::None => false,
        SentInstallation::One(credential) => {
            let found = FindInstallation::new(app.workbench.clone()).run(&credential).await?;
            found.ok_or(unknown)?;
            true
        }
        SentInstallation::Malformed => return Err(unknown),
    };

    if !app.ai.serves_signed_out() {
        return Err(ApiError::ai_unavailable(REFUSED));
    }
    if is_signed_in || has_installation {
        return Err(refused(
            StatusCode::CONFLICT,
            "installation_already_present",
        ));
    }
    if !NothingIn::is_sent(&body) {
        return Err(refused(StatusCode::BAD_REQUEST, "invalid_request"));
    }

    let now = app.workbench.clock.now();
    let allowance = app.ai.allowance(client, NetworkUse::Installing, now, REFUSED)?;
    let credential = IssueInstallation::new(app.workbench.clone()).run(&allowance).await?;
    let credential = credential.ok_or(refused(
        StatusCode::TOO_MANY_REQUESTS,
        "installation_rate_limited",
    ))?;

    let issued = InstallationOut::issued(&credential);
    Ok((StatusCode::CREATED, Json(issued)))
}
