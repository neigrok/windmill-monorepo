use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use domain::ids::TreeId;
use domain::plans::fork::ForkDescription;
use serde::{Deserialize, Serialize};

use crate::errors::InternalError;
use crate::internal::accounts::Accounts;
use crate::internal::routes::{InternalDoor, InternalDoors};
use crate::internal::signup_forks::SignupForks;

// The roadmap a fork link names.
#[derive(Deserialize)]
pub struct SignupForkDescribeIn {
    source: String,
}

// The words the magic-link mail shows of the roadmap it forks at sign-up.
#[derive(Serialize)]
pub struct SignupForkDescriptionOut {
    title: String,
    meta: String,
}

impl From<ForkDescription> for SignupForkDescriptionOut {
    fn from(description: ForkDescription) -> Self {
        let meta = match description.steps() {
            1 => "1 step".to_owned(),
            steps => format!("{steps} steps"),
        };

        Self {
            title: description.title().to_owned(),
            meta,
        }
    }
}

// `POST /internal/signup-forks/describe`: the source's title and step count, `404` where it is no open root.
pub async fn describe_signup_fork<A: Accounts, F: SignupForks>(
    State(doors): State<Arc<InternalDoors<A, F>>>,
    body: Bytes,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let asked: SignupForkDescribeIn =
            serde_json::from_slice(&body).map_err(InternalError::Body)?;
        let source = TreeId::new(&asked.source).map_err(InternalError::Source)?;

        let Some(described) = doors.forks().describe(source).await? else {
            return Err(InternalError::NoSource(source));
        };
        Ok(Json(SignupForkDescriptionOut::from(described)).into_response())
    }
    .await;

    InternalDoor::DescribeSignupFork.answer(began, answered)
}
