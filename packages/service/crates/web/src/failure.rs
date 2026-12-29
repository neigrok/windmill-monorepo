use std::error::Error;
use std::fmt;

use axum::http::StatusCode;
use serde_json::error::Category;

use crate::service_name::ServiceName;

// How a door's failure is told: the sender's to mend, ours for good, a moment's to pass, ours to report, or reported already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Refused,
    Failed,
    Transient,
    Fault,
    Reported,
}

impl Outcome {
    pub fn name(self) -> &'static str {
        match self {
            Self::Refused => "refused",
            Self::Failed => "failed",
            Self::Transient => "transient",
            Self::Fault | Self::Reported => "fault",
        }
    }
}

// Who sent the request that failed: anyone, through an app, or a service beside this one, whose refusal is worth a warning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sender {
    App,
    Service,
}

impl Sender {
    pub fn resends(self) -> &'static str {
        match self {
            Self::App => "shortly",
            Self::Service => "after a backoff",
        }
    }
}

// A request's failure, whichever door met it. A refusal says what to mend; no other failure's sentence says what failed.
#[derive(Debug)]
pub enum Failure {
    Refused {
        status: StatusCode,
        code: &'static str,
        sentence: String,
        logged: String,
    },
    Failed {
        status: StatusCode,
        code: &'static str,
        cause: String,
    },
    Busy {
        cause: String,
    },
    Fault {
        cause: String,
    },
    // A fault whose cause is in an ERROR line of its own already: one fault is one report.
    Reported {
        cause: String,
    },
}

impl Failure {
    pub fn refused(status: StatusCode, code: &'static str, refusal: &dyn fmt::Display) -> Self {
        Self::Refused {
            status,
            code,
            sentence: refusal.to_string(),
            logged: refusal.to_string(),
        }
    }

    // For a refusal whose sentence quotes what was sent, which may be a person's words in the wrong place.
    pub fn refused_quoting(
        status: StatusCode,
        code: &'static str,
        refusal: &dyn fmt::Display,
        logged: String,
    ) -> Self {
        Self::Refused {
            status,
            code,
            sentence: refusal.to_string(),
            logged,
        }
    }

    pub fn failed(status: StatusCode, code: &'static str, cause: &dyn fmt::Display) -> Self {
        Self::Failed {
            status,
            code,
            cause: cause.to_string(),
        }
    }

    pub fn busy(cause: &dyn fmt::Display) -> Self {
        Self::Busy {
            cause: cause.to_string(),
        }
    }

    pub fn fault(cause: &dyn fmt::Display) -> Self {
        Self::Fault {
            cause: cause.to_string(),
        }
    }

    pub fn reported(cause: &dyn fmt::Display) -> Self {
        Self::Reported {
            cause: cause.to_string(),
        }
    }

    pub fn outcome(&self) -> Outcome {
        match self {
            Self::Refused { .. } => Outcome::Refused,
            Self::Failed { .. } => Outcome::Failed,
            Self::Busy { .. } => Outcome::Transient,
            Self::Fault { .. } => Outcome::Fault,
            Self::Reported { .. } => Outcome::Reported,
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Self::Refused { status, .. } | Self::Failed { status, .. } => *status,
            Self::Busy { .. } => StatusCode::SERVICE_UNAVAILABLE,
            Self::Fault { .. } | Self::Reported { .. } => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { code, .. } | Self::Failed { code, .. } => code,
            Self::Busy { .. } => "busy",
            Self::Fault { .. } | Self::Reported { .. } => "internal",
        }
    }

    // As its sender reads it.
    pub fn sentence(&self, service: ServiceName, sender: Sender) -> String {
        let name = service.as_str();
        match self {
            Self::Refused { sentence, .. } => sentence.clone(),
            Self::Failed { .. } => format!(
                "the {name} service failed for good, and the failure is reported: sending it again answers the same"
            ),
            Self::Busy { .. } => format!(
                "the {name} service is busy for now: send the request again {}",
                sender.resends()
            ),
            Self::Fault { .. } | Self::Reported { .. } => {
                format!("the {name} service failed, and the failure is reported")
            }
        }
    }

    // One line for the operation it ended, at the level its outcome takes: a failure of ours reaches Sentry.
    pub fn log(&self, operation: &str, sender: Sender, micros: u128) {
        let status = self.status().as_u16();
        let outcome = self.outcome();
        match (outcome, sender) {
            (Outcome::Refused, Sender::App) => {
                tracing::info!(operation, outcome = outcome.name(), status, micros, error = %self);
            }
            (Outcome::Refused, Sender::Service)
            | (Outcome::Transient | Outcome::Reported, Sender::App | Sender::Service) => {
                tracing::warn!(operation, outcome = outcome.name(), status, micros, error = %self);
            }
            (Outcome::Failed | Outcome::Fault, Sender::App | Sender::Service) => {
                tracing::error!(operation, outcome = outcome.name(), status, micros, error = %self);
            }
        }
    }
}

// As its line tells it.
impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused { logged, .. } => formatter.write_str(logged),
            Self::Failed { cause, .. }
            | Self::Busy { cause }
            | Self::Fault { cause }
            | Self::Reported { cause } => formatter.write_str(cause),
        }
    }
}

impl Error for Failure {}

// Where a body stopped being what its door takes, for the log: serde's own words may quote what was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyFault {
    kind: Category,
    line: usize,
    column: usize,
}

impl BodyFault {
    pub fn new(error: &serde_json::Error) -> Self {
        Self {
            kind: error.classify(),
            line: error.line(),
            column: error.column(),
        }
    }
}

impl fmt::Display for BodyFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fault = match self.kind {
            Category::Io => "is not read past",
            Category::Syntax => "is no JSON from",
            Category::Data => "is not what the door takes at",
            Category::Eof => "ends early, at",
        };
        write!(
            formatter,
            "the body {fault} line {} column {}",
            self.line, self.column
        )
    }
}
