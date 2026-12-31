use std::error::Error;
use std::fmt;
use std::io;
use std::sync::Arc;

use actions::action::ActionError;
use axum::Json;
use axum::http::StatusCode;
use axum::http::header::{HeaderValue, RETRY_AFTER};
use axum::response::{IntoResponse, Response};
use domain::door::Provider;
use domain::ledger::ClaimRefusal;
use domain::mail::Undelivered;
use serde::Serialize;
use service_process::environment::ListenAddress;
use service_web::failure::{Failure, Sender};
use sqlx::migrate::MigrateError;
use storage::errors::StoreFault;

use crate::app::App;
use crate::windmill_one::ClaimError;

// Why a request is answered no: what its sender reads, and what its line tells.
#[derive(Debug)]
pub struct ApiError {
    body: ErrorOut,
    failure: Arc<Failure>,
    is_retried: bool,
}

#[derive(Debug, Serialize)]
pub struct ErrorOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
}

impl ApiError {
    // A refusal the apps tell by its status alone.
    pub fn uncoded(status: StatusCode, sentence: &'static str) -> Self {
        Self {
            body: ErrorOut {
                error: Some(sentence.to_owned()),
                error_description: None,
                detail: None,
                code: None,
            },
            failure: Arc::new(Failure::refused(status, "refused", &sentence)),
            is_retried: false,
        }
    }

    pub fn refused(status: StatusCode, code: &'static str, sentence: &'static str) -> Self {
        Self {
            body: ErrorOut {
                error: Some(sentence.to_owned()),
                error_description: None,
                detail: None,
                code: Some(code),
            },
            failure: Arc::new(Failure::refused(status, code, &sentence)),
            is_retried: false,
        }
    }

    pub fn with_detail(mut self, detail: &'static str) -> Self {
        self.body.detail = Some(detail);
        self
    }

    pub fn unauthorized(sentence: &'static str) -> Self {
        Self::uncoded(StatusCode::UNAUTHORIZED, sentence)
    }

    pub fn rate_limited(sentence: &'static str) -> Self {
        Self::refused(StatusCode::TOO_MANY_REQUESTS, "rate_limited", sentence)
    }

    // The next try finds the account gone, and begins a new one.
    pub fn erasing() -> Self {
        let sentence = "the account at this address is still being erased";
        Self {
            is_retried: true,
            ..Self::refused(StatusCode::SERVICE_UNAVAILABLE, "account-erasing", sentence)
        }
    }

    // Every refusal of a code reads the same, so none tells which addresses have an account or a mail.
    pub fn code_refused() -> Self {
        Self::refused(StatusCode::GONE, "expired", "That code didn't work")
            .with_detail("Check the digits, or send a fresh one.")
    }

    pub fn disagreeing_credentials() -> Self {
        Self::refused(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "Sign in again: this request's credentials do not name one signed-in account.",
        )
    }

    pub fn too_long(most_bytes: usize) -> Self {
        let sentence = format!("message must be 1-{most_bytes} characters");
        Self {
            failure: Arc::new(Failure::refused(
                StatusCode::BAD_REQUEST,
                "refused",
                &sentence,
            )),
            body: ErrorOut {
                error: Some(sentence),
                error_description: None,
                detail: None,
                code: None,
            },
            is_retried: false,
        }
    }

    pub fn ai_unavailable(sentence: &'static str) -> Self {
        Self::refused(
            StatusCode::SERVICE_UNAVAILABLE,
            "anonymous_ai_unavailable",
            sentence,
        )
    }

    pub fn no_passes() -> Self {
        Self::uncoded(StatusCode::NOT_FOUND, "AI passes are not configured")
    }

    pub fn no_apple() -> Self {
        Self::uncoded(StatusCode::NOT_FOUND, "apple sign-in is not configured")
    }

    pub fn no_google() -> Self {
        Self::uncoded(StatusCode::NOT_FOUND, "google sign-in is not configured")
    }

    pub fn no_restore_keys() -> Self {
        Self::uncoded(
            StatusCode::NOT_FOUND,
            "sign-in by a restore key is not configured",
        )
    }

    pub fn restore_key_unfit(cause: &dyn fmt::Display) -> Self {
        let status = StatusCode::BAD_REQUEST;
        let code = "restore-key-unfit";
        Self {
            failure: Arc::new(Failure::refused(status, code, cause)),
            ..Self::refused(status, code, "that is no key of this app and this session")
        }
    }

    pub fn restore_challenge_expired() -> Self {
        let sentence = "that challenge is used or its time is over";
        Self::refused(StatusCode::GONE, "restore-challenge-expired", sentence)
    }

    // Every refusal of a key reads the same, and the request's line says why.
    pub fn restore_key_refused(cause: &dyn fmt::Display) -> Self {
        let status = StatusCode::UNAUTHORIZED;
        let code = "restore-key-refused";
        Self {
            failure: Arc::new(Failure::refused(status, code, cause)),
            ..Self::refused(status, code, "that key opens no account")
        }
    }

    // The sender is told no more than that it failed, and the request's line says why. The iPhone knows Apple's by its status.
    pub fn provider_failed(provider: Provider, cause: &dyn fmt::Display) -> Self {
        let status = StatusCode::UNAUTHORIZED;
        let (code, answer) = match provider {
            Provider::Apple => {
                let sentence = "apple sign-in could not be completed";
                ("apple-failed", Self::uncoded(status, sentence))
            }
            Provider::Google => {
                let sentence = "google sign-in could not be completed";
                (
                    "google-failed",
                    Self::refused(status, "google-failed", sentence),
                )
            }
        };
        Self {
            failure: Arc::new(Failure::refused(status, code, cause)),
            ..answer
        }
    }

    pub fn identity_taken(provider: Provider) -> Self {
        let sentence = match provider {
            Provider::Apple => "that Apple ID already opens another account",
            Provider::Google => "that Google account already opens another account",
        };
        Self::refused(StatusCode::CONFLICT, "identity-taken", sentence)
    }

    pub fn google_nonce_expired() -> Self {
        let sentence = "Continue with Google again";
        Self::refused(StatusCode::GONE, "google-nonce-expired", sentence)
    }

    pub fn apple_return_expired() -> Self {
        let sentence = "Continue with Apple again";
        Self::refused(StatusCode::GONE, "apple-return-expired", sentence)
    }

    pub fn apple_ticket_expired() -> Self {
        let sentence = "Continue with Apple again";
        Self::refused(StatusCode::GONE, "apple-ticket-expired", sentence).with_detail(
            "Apple's sign-in lasts 15 minutes, and this one ran out. Nothing was created.",
        )
    }

    // As OAuth spells a refusal, its code first and in words what is wrong, where that is told.
    pub fn oauth(status: StatusCode, code: &'static str, sentence: &str) -> Self {
        Self {
            body: ErrorOut {
                error: Some(code.to_owned()),
                error_description: Some(sentence.to_owned()).filter(|told| !told.is_empty()),
                detail: None,
                code: None,
            },
            failure: Arc::new(Failure::refused(status, code, &sentence)),
            is_retried: false,
        }
    }

    pub fn login_required(sentence: &'static str) -> Self {
        Self::oauth(StatusCode::UNAUTHORIZED, "login_required", sentence)
    }

    // The door is shut to agents nobody knows yet, and this line is the only sign of it.
    pub fn crowded(unapproved: i64) -> Self {
        let status = StatusCode::SERVICE_UNAVAILABLE;
        let code = "temporarily_unavailable";
        let sentence = "too many clients have registered here recently; try again shortly";
        let cause = format!("{unapproved} clients nobody approved registered in the last hour");
        Self {
            failure: Arc::new(Failure::failed(status, code, &cause)),
            ..Self::oauth(status, code, sentence)
        }
    }

    pub fn undelivered(cause: &Undelivered) -> Self {
        let code = "unreachable";
        Self {
            body: ErrorOut {
                error: Some("Can't reach windmill.works".to_owned()),
                error_description: None,
                detail: Some("Nothing you've written is lost."),
                code: Some(code),
            },
            failure: Arc::new(Failure::failed(StatusCode::BAD_GATEWAY, code, cause)),
            is_retried: false,
        }
    }
}

// The phone says it in its own words, so it is told the code alone.
impl From<ClaimRefusal> for ApiError {
    fn from(refusal: ClaimRefusal) -> Self {
        let refused = |status, code| Failure::refused(status, code, &"the claim is refused");
        let away = "subscriptions_unavailable";
        let (code, failure) = match refusal {
            ClaimRefusal::AccountErased => return Self::unauthorized("sign in first"),
            ClaimRefusal::Invalid => {
                let code = "invalid_transaction";
                (code, refused(StatusCode::BAD_REQUEST, code))
            }
            ClaimRefusal::AnothersPurchase => {
                let code = "bound_to_another_account";
                (code, refused(StatusCode::CONFLICT, code))
            }
            ClaimRefusal::Away(cause) => (away, Failure::busy(&cause)),
            ClaimRefusal::Unanswered(cause) => (
                away,
                Failure::failed(StatusCode::SERVICE_UNAVAILABLE, away, &cause),
            ),
        };

        Self {
            body: ErrorOut {
                error: None,
                error_description: None,
                detail: None,
                code: Some(code),
            },
            failure: Arc::new(failure),
            is_retried: false,
        }
    }
}

impl From<ClaimError> for ApiError {
    fn from(error: ClaimError) -> Self {
        match error {
            ClaimError::Refused(refusal) => Self::from(refusal),
            ClaimError::Crowded => Self::from(ClaimRefusal::Away("the account's line is full")),
            ClaimError::Action(error) => Self::from(error),
        }
    }
}

impl From<ActionError> for ApiError {
    fn from(error: ActionError) -> Self {
        let failure = match &error {
            ActionError::Contended { .. } | ActionError::Store(StoreFault::Unreachable) => {
                Failure::busy(&error)
            }
            ActionError::Store(StoreFault::Refused { .. } | StoreFault::Unread { .. }) => {
                Failure::fault(&error)
            }
        };

        Self {
            body: ErrorOut {
                error: Some(failure.sentence(App::NAME, Sender::App)),
                error_description: None,
                detail: None,
                code: Some(failure.code()),
            },
            failure: Arc::new(failure),
            is_retried: false,
        }
    }
}

// The failure goes with the answer to the request's line, which is written once it is whole.
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (self.failure.status(), Json(self.body)).into_response();
        if self.is_retried {
            response.headers_mut().insert(RETRY_AFTER, HeaderValue::from_static("1"));
        }
        response.extensions_mut().insert(self.failure);
        response
    }
}

// Why no pass is given. The apps know its codes by name, so whatever fails of ours is `unavailable` to them.
#[derive(Debug)]
pub struct PassError(ApiError);

impl From<ApiError> for PassError {
    fn from(error: ApiError) -> Self {
        let code = "unavailable";
        let failure = match &*error.failure {
            Failure::Refused { .. } | Failure::Failed { .. } => return Self(error),
            Failure::Busy { .. } => error.failure,
            Failure::Fault { cause } | Failure::Reported { cause } => {
                let status = StatusCode::SERVICE_UNAVAILABLE;
                Arc::new(Failure::failed(status, code, cause))
            }
        };

        Self(ApiError {
            body: ErrorOut {
                code: Some(code),
                ..error.body
            },
            failure,
            is_retried: false,
        })
    }
}

impl From<ActionError> for PassError {
    fn from(error: ActionError) -> Self {
        Self::from(ApiError::from(error))
    }
}

impl IntoResponse for PassError {
    fn into_response(self) -> Response {
        self.0.into_response()
    }
}

#[derive(Debug)]
pub enum StartError {
    Client(reqwest::Error),
    Store(StoreFault),
    Migrate(MigrateError),
    Threads(io::Error),
    Signals(io::Error),
    Bind {
        address: ListenAddress,
        error: io::Error,
    },
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Client(error) => write!(formatter, "no client for a vendor: {error}"),
            Self::Store(fault) => write!(formatter, "{fault}"),
            Self::Migrate(error) => write!(formatter, "the database is not migrated: {error}"),
            Self::Threads(error) => write!(formatter, "no thread starts: {error}"),
            Self::Signals(error) => write!(formatter, "no signal is listened for: {error}"),
            Self::Bind { address, error } => {
                write!(
                    formatter,
                    "{} is not listened on: {error}",
                    address.as_str()
                )
            }
        }
    }
}

impl Error for StartError {}
