use std::sync::Arc;

use actions::action::Action;
use actions::decide_consent::{ConsentDecision, DecideConsent, DecisionOutcome};
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use domain::consent::{ConsentRefused, ConsentRequest};

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::parameters::Parameters;
use crate::schemas::{DecisionIn, DecisionOut};

const NOBODY: &str = "sign in to authorize";

// A person's yes or no. It lets an agent into their account, so no other site may send it for them.
pub async fn decide_consent(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<DecisionOut>, ApiError> {
    app.pages.check_json(&headers)?;
    let signed_in = visitor.0.signed_in().ok_or_else(|| ApiError::login_required(NOBODY))?;
    let refused = |code: &'static str, sentence: &str| {
        Err(ApiError::oauth(StatusCode::BAD_REQUEST, code, sentence))
    };
    let Ok(sent) = serde_json::from_slice::<DecisionIn>(&body) else {
        let sentence = "expected a JSON object of text, its approve true or false";
        return refused("invalid_request", sentence);
    };

    let state = sent.state.clone();
    let decision = ConsentDecision {
        session: signed_in.session().digest().clone(),
        is_approved: sent.approve,
        request: ConsentRequest::from(sent),
    };
    let decide = DecideConsent::new(app.workbench.clone(), app.mcp.clone());
    let redirect = match decide.run(&decision).await? {
        DecisionOutcome::Approved { redirect, code } => {
            let pairs = [("code", code.as_str()), ("state", &state)];
            redirect.with_query(&Parameters::encoded(&pairs))
        }
        DecisionOutcome::Declined { redirect } => {
            let pairs = [("error", "access_denied"), ("state", &state)];
            redirect.with_query(&Parameters::encoded(&pairs))
        }
        DecisionOutcome::NobodySignedIn => return Err(ApiError::login_required(NOBODY)),
        DecisionOutcome::Refused(ConsentRefused::Resource(_)) => {
            return refused("invalid_target", &app.foreign_resource());
        }
        DecisionOutcome::Refused(ConsentRefused::Scope(_)) => {
            return refused("invalid_scope", &app.foreign_scope());
        }
        DecisionOutcome::Refused(
            ConsentRefused::UnknownClient
            | ConsentRefused::ForeignRedirect
            | ConsentRefused::ResponseType(_)
            | ConsentRefused::Challenge(_),
        ) => {
            return refused(
                "invalid_request",
                "authorization request is no longer valid",
            );
        }
    };

    Ok(Json(DecisionOut { redirect }))
}
