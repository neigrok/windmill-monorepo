use std::sync::Arc;

use actions::action::Action;
use actions::end_apple_walk::{EndAppleWalk, WalkReturn};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use domain::caller::Caller;
use domain::secrets::Digest;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::identity_answer::answer_identity;
use crate::schemas::{AppleReturnIn, Fields};

// The app is back from Apple's page, with the code its link carried and the verifier that never left it.
pub async fn apple_browser(
    State(app): State<Arc<App>>,
    Visitor(caller): Visitor,
    headers: HeaderMap,
    Fields(sent): Fields<AppleReturnIn>,
) -> Result<Response, ApiError> {
    app.pages.check_json(&headers)?;
    app.apple.as_ref().filter(|apple| apple.serves_browsers()).ok_or_else(ApiError::no_apple)?;

    // Who sends a credential asks for a door to that account, so one whose session has ended never opens another.
    match caller {
        Caller::Anonymous | Caller::SignedIn(_) => {}
        Caller::Lapsed | Caller::Refused => return Err(ApiError::disagreeing_credentials()),
    }

    let brought = WalkReturn {
        code: Digest::new(&sent.return_code.unwrap_or_default()),
        verifier: Digest::new(&sent.verifier.unwrap_or_default()),
    };
    let identity = EndAppleWalk::new(app.workbench.clone()).run(&brought).await?;
    let identity = identity.ok_or_else(ApiError::apple_return_expired)?;

    answer_identity(&app, &caller, &headers, identity).await
}
