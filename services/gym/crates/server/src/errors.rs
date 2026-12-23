use std::error::Error;
use std::fmt;

use actions::errors::WriteFailure;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::http::StatusCode;
use binding::errors::BindError;
use domain::errors::{IdError, QueryError, Reason, Refusal};
use mcp::catalogue::ContractError;
use service_shell::errors::{StartError as HostError, UnreadBody};
use service_shell::failure::{BodyFault, Failure};
use service_shell::line::NoPlace;
use service_shell::public::app_admission::AppInadmissible;
use sync_http::errors::ShareRefusal;
use sync_server::errors::StoreFault;
use tokio::task::JoinError;

// Why the service never served: gym's own rails, its tools' contract, or a step every product's start has.
#[derive(Debug)]
pub enum StartError {
    Binding(BindError),
    Contract(ContractError),
    Host(HostError),
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Binding(error) => write!(formatter, "gym's rails did not bind: {error}"),
            Self::Contract(error) => write!(formatter, "gym's tools do not load: {error}"),
            Self::Host(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for StartError {}

impl From<HostError> for StartError {
    fn from(error: HostError) -> Self {
        Self::Host(error)
    }
}

// What a REST request sent that its route takes nothing from.
#[derive(Debug)]
pub enum SentError {
    Path(PathRejection),
    Id(IdError),
    Query(QueryRejection),
    Body(serde_json::Error),
    Bounds(QueryError),
    CursorAlone,
    RangeUnbounded,
    RangeOfAll,
    TimeZone,
}

impl fmt::Display for SentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(error) => write!(formatter, "{error}"),
            Self::Id(error) => write!(formatter, "{error}"),
            Self::Query(error) => write!(formatter, "{error}"),
            Self::Body(error) => write!(
                formatter,
                "the body is not the JSON object the route takes: {error}"
            ),
            Self::Bounds(error) => write!(formatter, "{error}"),
            Self::CursorAlone => write!(
                formatter,
                "beforeId alone names no place in the log: send the same workout's start as before"
            ),
            Self::RangeUnbounded => write!(
                formatter,
                "a link to a range names both of its ends: send from and until"
            ),
            Self::RangeOfAll => write!(
                formatter,
                "a link to the whole log takes no from and no until: send the scope range with them"
            ),
            Self::TimeZone => write!(
                formatter,
                "timeZone is no zone of the IANA database, such as Europe/Paris"
            ),
        }
    }
}

impl Error for SentError {}

impl From<IdError> for SentError {
    fn from(error: IdError) -> Self {
        Self::Id(error)
    }
}

impl From<QueryRejection> for SentError {
    fn from(rejection: QueryRejection) -> Self {
        Self::Query(rejection)
    }
}

impl From<QueryError> for SentError {
    fn from(error: QueryError) -> Self {
        Self::Bounds(error)
    }
}

// Why a REST route did not answer.
#[derive(Debug)]
pub struct ApiError(Failure);

impl ApiError {
    // One answer for a link that is over, one that was ended and one that never was: it tells a stranger nothing.
    pub fn no_such_link() -> Self {
        let sentence = "this link opens nothing: it ran out, was ended or never was";
        Self(Failure::refused(
            StatusCode::NOT_FOUND,
            "no-such-link",
            &sentence,
        ))
    }

    // The engine turned down what gym let through, which no one who asked can mend.
    pub fn stopped(code: &str) -> Self {
        let cause = format!("the engine stopped the write by {code:?}");
        Self(Failure::fault(&cause))
    }

    pub fn into_failure(self) -> Failure {
        self.0
    }
}

impl From<UnreadBody> for ApiError {
    fn from(unread: UnreadBody) -> Self {
        Self(Failure::from(&unread))
    }
}

impl From<AppInadmissible> for ApiError {
    fn from(inadmissible: AppInadmissible) -> Self {
        Self(Failure::from(inadmissible))
    }
}

// What serde and axum say of a body or a query may quote it, so its line says where it broke or nothing of it.
impl From<SentError> for ApiError {
    fn from(error: SentError) -> Self {
        let (code, logged) = match &error {
            SentError::Path(_) | SentError::Id(_) => ("bad-id", error.to_string()),
            SentError::Query(_) => ("bad-query", "the query is not the route's".to_owned()),
            SentError::Body(fault) => ("bad-body", BodyFault::new(fault).to_string()),
            SentError::Bounds(_) | SentError::CursorAlone | SentError::TimeZone => {
                ("bad-query", error.to_string())
            }
            SentError::RangeUnbounded | SentError::RangeOfAll => ("bad-body", error.to_string()),
        };

        Self(Failure::refused_quoting(
            StatusCode::BAD_REQUEST,
            code,
            &error,
            logged,
        ))
    }
}

impl From<Refusal> for ApiError {
    fn from(refusal: Refusal) -> Self {
        let reason = refusal.reason();
        let status = match reason {
            Reason::UnknownRecord | Reason::RecordDead | Reason::UnknownMovement => {
                StatusCode::NOT_FOUND
            }
            Reason::IdTaken
            | Reason::WorkoutFinished
            | Reason::WorkoutOpen
            | Reason::WorkoutOverlap { .. }
            | Reason::WorkoutHeld
            | Reason::PlanLogged(_)
            | Reason::ProposalSettled { .. }
            | Reason::ProposalSuperseded(_)
            | Reason::MessageFinal => StatusCode::CONFLICT,
            Reason::Invalid | Reason::BadInstant => StatusCode::UNPROCESSABLE_ENTITY,
        };

        // The sentence names the id that was sent, which may be a link's token in the wrong place.
        let logged = reason.code().to_owned();
        Self(Failure::refused_quoting(
            status,
            reason.code(),
            &refusal,
            logged,
        ))
    }
}

// Its address has as many requests under way as one may, or the answers wait to be read by whoever asked for them.
impl From<ShareRefusal> for ApiError {
    fn from(refusal: ShareRefusal) -> Self {
        Self(Failure::busy(&refusal))
    }
}

impl From<NoPlace> for ApiError {
    fn from(no_place: NoPlace) -> Self {
        Self(Failure::busy(&no_place))
    }
}

// A task ends short only by a panic, which has its ERROR line already, or with the service. What panicked may quote a log.
impl From<JoinError> for ApiError {
    fn from(_: JoinError) -> Self {
        Self(Failure::reported(&"the read ended before its answer"))
    }
}

impl From<WriteFailure> for ApiError {
    fn from(failure: WriteFailure) -> Self {
        if let WriteFailure::Admission(fault) = &failure {
            return Self(Failure::reported(fault));
        }

        match failure.is_transient() {
            true => Self(Failure::busy(&failure)),
            false => Self(Failure::fault(&failure)),
        }
    }
}

impl From<StoreFault> for ApiError {
    fn from(fault: StoreFault) -> Self {
        match fault {
            StoreFault::Transient(_) => Self(Failure::busy(&fault)),
            StoreFault::Fault(_) => Self(Failure::fault(&fault)),
        }
    }
}
