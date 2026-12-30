use std::sync::Arc;

use actions::action::Action;
use actions::admit_installation::{Admission, AdmitInstallation, AskingInstallation};
use actions::find_installation::FindInstallation;
use actions::read_standing::ReadStanding;
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use domain::ai_pass::{PassClaims, PassSubject, UseVerdict};
use domain::caller::Caller;
use domain::installation::NetworkUse;

use crate::ai_access::SentInstallation;
use crate::app::App;
use crate::caller::{Client, Visitor};
use crate::errors::{ApiError, PassError};
use crate::schemas::{PassIn, PassOut};

const REFUSED: &str = "AI access could not be started.";

// A pass for ten minutes at the AI service, for the account signed in or, where nobody is, for the app itself.
pub async fn sign_pass(
    State(app): State<Arc<App>>,
    Client(client): Client,
    visitor: Result<Visitor, ApiError>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<PassOut>, PassError> {
    let refused = |status, code| PassError::from(ApiError::refused(status, code, REFUSED));
    let unknown_installation = || refused(StatusCode::UNAUTHORIZED, "invalid_installation");
    let settings = app.ai.passes().ok_or(ApiError::no_passes())?;
    app.pages.check_json(&headers)?;

    let asked = PassIn::parse(&body);
    let asked = asked.ok_or(refused(StatusCode::BAD_REQUEST, "invalid_request"))?;
    match settings.uses.judge(&asked.r#use, asked.version) {
        UseVerdict::Served => {}
        UseVerdict::Unknown => return Err(refused(StatusCode::BAD_REQUEST, "invalid_request")),
        UseVerdict::TooOld => {
            return Err(refused(
                StatusCode::UPGRADE_REQUIRED,
                "client-update-required",
            ));
        }
    }

    let visitor = visitor?;
    let sent = SentInstallation::new(&headers);
    let account = match (&visitor.0, &sent) {
        (Caller::Lapsed | Caller::Refused, _) | (Caller::Anonymous, SentInstallation::None) => {
            return Err(refused(StatusCode::UNAUTHORIZED, "unauthenticated"));
        }
        (Caller::Anonymous, _) => None,
        (Caller::SignedIn(signed_in), _) => Some(signed_in.account()),
    };
    let installation = match sent {
        SentInstallation::None => None,
        SentInstallation::Malformed => return Err(unknown_installation()),
        SentInstallation::One(credential) => {
            let found = FindInstallation::new(app.workbench.clone()).run(&credential).await?;
            Some(found.ok_or_else(unknown_installation)?)
        }
    };

    let subject = match (account, &installation) {
        (Some(account), installation) => {
            let standing = ReadStanding::new(app.workbench.clone(), Arc::clone(&app.owners));
            let own = installation.as_ref();
            let own = own.filter(|installation| installation.account() == Some(account.id()));
            PassSubject::Account {
                account: account.id(),
                plan: standing.run(account).await?.pass_plan(),
                installation: own.map(|installation| installation.id()),
            }
        }
        (None, Some(installation)) if installation.account().is_some() => {
            return Err(refused(StatusCode::CONFLICT, "device_bound"));
        }
        (None, Some(_)) if !app.ai.serves_signed_out() => {
            return Err(ApiError::ai_unavailable(REFUSED).into());
        }
        (None, Some(installation)) => PassSubject::Installation(installation.id()),
        (None, None) => return Err(refused(StatusCode::UNAUTHORIZED, "unauthenticated")),
    };
    if !app.ai.admits(&subject) {
        return Err(refused(StatusCode::TOO_MANY_REQUESTS, "rate_limited"));
    }

    let now = app.workbench.clock.now();
    if let (None, Some(installation)) = (account, &installation) {
        let asking = AskingInstallation {
            credential: installation.credential().clone(),
            allowance: app.ai.allowance(client, NetworkUse::AskingForPass, now, REFUSED)?,
        };
        match AdmitInstallation::new(app.workbench.clone()).run(&asking).await? {
            Admission::Admitted => {}
            Admission::Bound => return Err(refused(StatusCode::CONFLICT, "device_bound")),
            Admission::Crowded => {
                return Err(refused(StatusCode::TOO_MANY_REQUESTS, "rate_limited"));
            }
            Admission::Unknown => return Err(unknown_installation()),
        }
    }

    let claims = PassClaims::new(subject, asked.client.into(), now);
    Ok(Json(PassOut::new(settings.signer.sign(&claims))))
}
