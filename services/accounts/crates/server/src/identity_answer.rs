use actions::action::Action;
use actions::attach_door::{AttachDoor, DoorRequest};
use actions::sign_in_by_provider::{
    ProviderOutcome, ProviderSignIn, ProviderVisit, SignInByProvider,
};
use axum::Json;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use domain::caller::Caller;
use domain::door::{DoorRefused, Identity};

use crate::app::App;
use crate::caller::Sent;
use crate::errors::ApiError;
use crate::schemas::{AttachedOut, ProviderSignInOut, TicketOut, UserOut};

// A provider's proven word, however it was brought: a door for who is signed in, and a sign-in for who is not.
pub async fn answer_identity(
    app: &App,
    caller: &Caller,
    headers: &HeaderMap,
    identity: Identity,
) -> Result<Response, ApiError> {
    let provider = identity.provider;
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
            Err(DoorRefused::OpensAnother) => Err(ApiError::identity_taken(provider)),
            Err(refused @ DoorRefused::NoAddress) => {
                Err(ApiError::provider_failed(provider, &refused))
            }
        };
    }

    let visit = ProviderVisit {
        identity,
        user_agent: Sent::new(headers).user_agent(),
    };
    match SignInByProvider::new(app.workbench.clone()).run(&visit).await? {
        ProviderOutcome::SignedIn(sign_in) => Ok(answer_sign_in(app, &sign_in)),
        ProviderOutcome::Ticketed { ticket, expires_at } => Ok(Json(TicketOut {
            apple_ticket: ticket.as_str().to_owned(),
            expires_at: expires_at.get(),
        })
        .into_response()),
        ProviderOutcome::Refused => {
            Err(ApiError::provider_failed(provider, &DoorRefused::NoAddress))
        }
        ProviderOutcome::Erasing => Err(ApiError::erasing()),
    }
}

pub fn answer_sign_in(app: &App, sign_in: &ProviderSignIn) -> Response {
    let body = ProviderSignInOut {
        user: UserOut::from(&sign_in.account),
        session: sign_in.token.as_str().to_owned(),
        created: sign_in.is_new,
        private_email: sign_in.is_private,
    };

    let mut response = Json(body).into_response();
    app.cookies.set_session(response.headers_mut(), &sign_in.token);
    response
}
