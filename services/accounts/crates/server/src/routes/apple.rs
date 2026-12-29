use std::sync::Arc;

use actions::action::Action;
use actions::attach_door::{AttachDoor, DoorRequest};
use actions::sign_in_by_provider::{ProviderOutcome, ProviderVisit, SignInByProvider};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::account::DisplayName;
use domain::caller::Caller;
use domain::door::{DoorRefused, Identity};

use crate::app::App;
use crate::caller::{Sent, Visitor};
use crate::errors::ApiError;
use crate::routes::create_apple_account::signed_in_by_apple;
use crate::schemas::{AppleCodeIn, AttachedOut, Fields, TicketOut, UserOut};

pub async fn apple(
    State(app): State<Arc<App>>,
    Visitor(caller): Visitor,
    headers: HeaderMap,
    Fields(sent): Fields<AppleCodeIn>,
) -> Result<Response, ApiError> {
    app.pages.check_json(&headers)?;
    let apple = app.apple.as_ref().filter(|apple| apple.redeems_codes());
    let apple = apple.ok_or_else(ApiError::no_apple)?;

    let code = sent.authorization_code.filter(|code| !code.is_empty());
    let code = code.ok_or(ApiError::uncoded(
        StatusCode::BAD_REQUEST,
        "missing authorization code",
    ))?;
    if caller == Caller::Refused {
        return Err(ApiError::disagreeing_credentials());
    }

    let identity = apple.redeem(&code, app.workbench.clock.now()).await;
    let identity = identity.map_err(|error| ApiError::apple_failed(&error))?;
    proven(&app, &caller, &headers, identity, sent.name).await
}

// Apple's word, however it was brought: a door for who is signed in, and a sign-in for who is not.
pub async fn proven(
    app: &App,
    caller: &Caller,
    headers: &HeaderMap,
    identity: Identity,
    name: Option<String>,
) -> Result<Response, ApiError> {
    if let Some(signed_in) = caller.signed_in() {
        let request = DoorRequest {
            account: signed_in.account().id(),
            identity,
        };
        return match AttachDoor::new(app.workbench.clone()).run(&request).await? {
            Ok(()) => Ok(Json(AttachedOut {
                user: UserOut::from(signed_in.account()),
                attached: true,
            })
            .into_response()),
            Err(DoorRefused::OpensAnother) => Err(ApiError::identity_taken()),
            Err(refused @ DoorRefused::NoAddress) => Err(ApiError::apple_failed(&refused)),
        };
    }

    let visit = ProviderVisit {
        identity: Identity {
            name: name.as_deref().and_then(DisplayName::parse),
            ..identity
        },
        user_agent: Sent::new(headers).user_agent(),
    };
    match SignInByProvider::new(app.workbench.clone()).run(&visit).await? {
        ProviderOutcome::SignedIn(sign_in) => Ok(signed_in_by_apple(app, &sign_in)),
        ProviderOutcome::Ticketed { ticket, expires_at } => Ok(Json(TicketOut {
            apple_ticket: ticket.as_str().to_owned(),
            expires_at: expires_at.get(),
        })
        .into_response()),
        ProviderOutcome::Refused => Err(ApiError::apple_failed(&DoorRefused::NoAddress)),
        ProviderOutcome::Erasing => Err(ApiError::erasing()),
    }
}
