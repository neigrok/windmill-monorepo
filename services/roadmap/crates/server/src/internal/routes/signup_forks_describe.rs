use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::extract::rejection::BytesRejection;
use axum::response::{IntoResponse, Response};
use product_roadmap::ids::TreeId;
use product_roadmap::plans::fork::ForkDescription;
use serde::{Deserialize, Serialize};
use service_shell::errors::InternalError;
use service_shell::internal::doors::InternalDoor;

use crate::errors::SignupError;
use crate::internal::signup_forks::SignupForks;
use crate::product::ROADMAP;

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
pub async fn describe_signup_fork<F: SignupForks>(
    State(forks): State<Arc<F>>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, SignupError> = async {
        let asked: SignupForkDescribeIn =
            serde_json::from_slice(&body.map_err(InternalError::from)?)
                .map_err(InternalError::Body)?;
        let source = TreeId::new(&asked.source).map_err(SignupError::Source)?;

        let Some(described) = forks.describe(source).await? else {
            return Err(SignupError::NoSource(source));
        };
        Ok(Json(SignupForkDescriptionOut::from(described)).into_response())
    }
    .await;

    InternalDoor::new(ROADMAP, "describe_signup_fork").answer(began, answered)
}
