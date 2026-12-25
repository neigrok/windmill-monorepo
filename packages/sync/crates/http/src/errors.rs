use std::error::Error;
use std::fmt;

use axum::http::StatusCode;
use sync_core::limits::ByteCount;
use sync_server::envelope::ErrorCode;
use sync_server::errors::{ActionFault, CredentialsFault, EngineRefusal, Panic};
use sync_server::failure_window::FailureWindow;

use crate::line::Operation;

// What an exchange may not take, by whose bound it meets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareRefusal {
    ClientExchanges { most: usize },
    ClientHeld { asked: ByteCount, bound: ByteCount },
    DoorsHeld { asked: ByteCount, bound: ByteCount },
}

impl ShareRefusal {
    pub fn name(self) -> &'static str {
        match self {
            Self::ClientExchanges { .. } => "client-exchanges",
            Self::ClientHeld { .. } => "client-held",
            Self::DoorsHeld { .. } => "doors-held",
        }
    }
}

impl fmt::Display for ShareRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClientExchanges { most } => write!(
                formatter,
                "its client has {most} exchanges under way already"
            ),
            Self::ClientHeld { asked, bound } => write!(
                formatter,
                "its client would hold {} bytes of the {} it may",
                asked.get(),
                bound.get()
            ),
            Self::DoorsHeld { asked, bound } => write!(
                formatter,
                "the doors would hold {} bytes of the {} they may",
                asked.get(),
                bound.get()
            ),
        }
    }
}

impl Error for ShareRefusal {}

// Why a request to become a live socket is answered before anyone is served, by a bare status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakeRefusal {
    // A browser's page from an origin the service does not name.
    Origin,
    // Over HTTP/2 a socket would ride a stream whose buffers no gate reaches.
    NotHttp11,
    NotAnUpgrade,
    NotVersion13,
    NoKey,
}

impl HandshakeRefusal {
    pub fn status(self) -> StatusCode {
        match self {
            Self::Origin => StatusCode::FORBIDDEN,
            Self::NotHttp11 | Self::NotAnUpgrade | Self::NotVersion13 | Self::NoKey => {
                StatusCode::BAD_REQUEST
            }
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Origin => "untrusted-origin",
            Self::NotHttp11 => "not-http1",
            Self::NotAnUpgrade => "not-an-upgrade",
            Self::NotVersion13 => "not-version-13",
            Self::NoKey => "no-key",
        }
    }
}

// Why a door answers itself: the head was refused before its body was read, or the action did not run or answer.
#[derive(Debug)]
pub enum Unserved {
    Refused(ErrorCode),
    Share(ShareRefusal),
    Engine(EngineRefusal),
    Fault(ActionFault),
    // A fault whose line is written, by the outcome the request's own line gives it.
    Logged(&'static str),
    Body(axum::Error),
}

impl Unserved {
    // Writes the line of a fault, once, where it came to light. Nothing else has one.
    pub fn logged(self, operation: Operation) -> Self {
        let outcome = self.name();
        let Self::Fault(fault) = self else {
            return self;
        };

        let operation = operation.name();
        match fault.is_transient() {
            true => tracing::warn!(operation, %fault, "a request has no answer"),
            false => tracing::error!(operation, %fault, "a request has no answer"),
        }
        Self::Logged(outcome)
    }

    // Tells of a bound that was met, once a window for each: an error for one all share, a warning for a client's own.
    pub fn tell(&self, bounds: &FailureWindow, operation: Operation) {
        let operation = operation.name();

        match self {
            Self::Share(ShareRefusal::DoorsHeld { .. })
            | Self::Engine(EngineRefusal::QueueFull)
                if bounds.opens(self.name()) =>
            {
                tracing::error!(operation, refusal = %self, "the service has no room for one more request")
            }
            Self::Share(ShareRefusal::ClientExchanges { .. } | ShareRefusal::ClientHeld { .. })
                if bounds.opens(self.name()) =>
            {
                tracing::warn!(operation, refusal = %self, "a client has no room for one more request")
            }
            Self::Refused(_)
            | Self::Share(_)
            | Self::Engine(_)
            | Self::Fault(_)
            | Self::Logged(_)
            | Self::Body(_) => {}
        }
    }

    // A body that broke off is asked for again, never called malformed: a client drops a push so answered.
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::Refused(code) => *code,
            Self::Share(_) | Self::Engine(_) | Self::Fault(_) | Self::Logged(_) | Self::Body(_) => {
                ErrorCode::Unavailable
            }
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Refused(code) => code.name(),
            Self::Share(refusal) => refusal.name(),
            Self::Engine(EngineRefusal::QueueFull) => "queue-full",
            Self::Engine(EngineRefusal::Closed) => "stopping",
            Self::Fault(ActionFault::Store(_) | ActionFault::Credentials(_)) => "faulted",
            Self::Fault(ActionFault::Panicked(_)) => "panicked",
            Self::Logged(outcome) => outcome,
            Self::Body(_) => "broken-body",
        }
    }
}

impl From<ErrorCode> for Unserved {
    fn from(code: ErrorCode) -> Self {
        Self::Refused(code)
    }
}

impl From<ShareRefusal> for Unserved {
    fn from(refusal: ShareRefusal) -> Self {
        Self::Share(refusal)
    }
}

impl From<EngineRefusal> for Unserved {
    fn from(refusal: EngineRefusal) -> Self {
        Self::Engine(refusal)
    }
}

impl From<ActionFault> for Unserved {
    fn from(fault: ActionFault) -> Self {
        Self::Fault(fault)
    }
}

impl From<CredentialsFault> for Unserved {
    fn from(fault: CredentialsFault) -> Self {
        Self::Fault(ActionFault::Credentials(fault))
    }
}

impl From<Panic> for Unserved {
    fn from(panic: Panic) -> Self {
        Self::Fault(ActionFault::Panicked(panic))
    }
}

impl From<axum::Error> for Unserved {
    fn from(error: axum::Error) -> Self {
        Self::Body(error)
    }
}

impl fmt::Display for Unserved {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(code) => write!(formatter, "the request is refused: {}", code.name()),
            Self::Share(refusal) => write!(formatter, "{refusal}"),
            Self::Engine(refusal) => write!(formatter, "{refusal}"),
            Self::Fault(fault) => write!(formatter, "{fault}"),
            Self::Logged(outcome) => write!(formatter, "the request ended {outcome}"),
            Self::Body(error) => write!(formatter, "the body broke off: {error}"),
        }
    }
}

impl Error for Unserved {}
