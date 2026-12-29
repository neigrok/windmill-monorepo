use std::sync::Arc;

use actions::action::Action;
use actions::exchange_code::ExchangeCode;
use actions::renew_tokens::{RenewTokens, TokenRenewal};
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, HeaderName};
use domain::consent::CodeExchange;
use domain::secrets::Digest;

use crate::app::App;
use crate::errors::ApiError;
use crate::parameters::Parameters;
use crate::schemas::TokensOut;

// An agent comes with a code or with a refresh token, and leaves with a pair. Why one opens nothing is told to nobody.
pub async fn issue_tokens(
    State(app): State<Arc<App>>,
    body: Bytes,
) -> Result<([(HeaderName, &'static str); 1], Json<TokensOut>), ApiError> {
    let sent = Parameters::new(&body);
    let refused = |code: &'static str, sentence: &str| {
        Err(ApiError::oauth(StatusCode::BAD_REQUEST, code, sentence))
    };
    if !app.mcp.is_asked_by(sent.text("resource")) {
        return refused("invalid_target", &app.foreign_resource());
    }

    let issued = match sent.text("grant_type") {
        "authorization_code" => {
            let exchange = CodeExchange {
                code: Digest::new(sent.text("code")),
                client: sent.text("client_id").to_owned(),
                redirect: sent.text("redirect_uri").to_owned(),
                verifier: sent.text("code_verifier").to_owned(),
            };
            ExchangeCode::new(app.workbench.clone()).run(&exchange).await?
        }
        "refresh_token" => {
            let renewal = TokenRenewal {
                refresh: Digest::new(sent.text("refresh_token")),
                client: sent.text("client_id").to_owned(),
            };
            RenewTokens::new(app.workbench.clone(), app.mcp.clone()).run(&renewal).await?
        }
        _ => return refused("unsupported_grant_type", ""),
    };
    let Some(issued) = issued else {
        return refused("invalid_grant", "");
    };

    Ok(([(CACHE_CONTROL, "no-store")], Json(TokensOut::from(issued))))
}
