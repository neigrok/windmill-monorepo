use std::sync::Arc;

use actions::request_sign_in_mail::{AskedFrom, MailOutcome, RequestSignInMail, SignInMailRequest};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use domain::account::Email;
use domain::sign_in::ForkSource;

use crate::app::App;
use crate::caller::Client;
use crate::errors::ApiError;
use crate::schemas::{Fields, MagicLinkIn, MailSentOut};

pub async fn magic_link(
    State(app): State<Arc<App>>,
    Client(client): Client,
    Fields(asked): Fields<MagicLinkIn>,
) -> Result<Json<MailSentOut>, ApiError> {
    if !app.limits.admits_mail(client) {
        return Err(ApiError::rate_limited("rate limited"));
    }

    let email = Email::parse(asked.email.as_deref().unwrap_or_default());
    let email = email.ok_or(ApiError::refused(
        StatusCode::BAD_REQUEST,
        "invalid_email",
        "That address looks unfinished — check the ending.",
    ))?;
    let request = SignInMailRequest {
        email,
        asked_from: match asked.door.as_deref() {
            Some("app") => AskedFrom::App,
            Some(_) | None => AskedFrom::Web,
        },
        fork_source: asked.fork_of.as_deref().and_then(ForkSource::parse),
    };

    let action = RequestSignInMail::new(
        app.workbench.clone(),
        Arc::clone(&app.postman),
        Arc::clone(&app.doors),
        app.reviewer.clone(),
    );
    match action.send(&request).await? {
        MailOutcome::Sent => Ok(Json(MailSentOut { status: "sent" })),
        MailOutcome::TooManyMails => Err(ApiError::rate_limited(
            "That's a few links in a row. Check your spam folder first — or try again in 10 minutes.",
        )),
        MailOutcome::Undelivered(cause) => Err(ApiError::undelivered(&cause)),
    }
}
