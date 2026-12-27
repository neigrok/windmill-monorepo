use std::error::Error;
use std::fmt;

use device_app::report::{Cause, Report};
use device_app::turn::Turn;

#[derive(uniffi::Record)]
#[uniffi(name = "Turn")]
pub struct TurnOut {
    pub reports: Vec<ReportOut>,
}

impl From<Turn> for TurnOut {
    fn from(turn: Turn) -> Self {
        TurnOut {
            reports: turn.reports().iter().map(ReportOut::from).collect(),
        }
    }
}

// Why a call failed: a panic, whose place is absent where it named none, or a failure by our own word for it.
#[derive(Debug, uniffi::Enum)]
#[uniffi(name = "Cause")]
pub enum CauseOut {
    Panic {
        file: Option<String>,
        line: Option<u32>,
    },
    Failure {
        word: String,
        code: Option<i32>,
    },
}

impl From<&Cause> for CauseOut {
    fn from(cause: &Cause) -> Self {
        match cause {
            Cause::Panic(place) => CauseOut::Panic {
                file: place.as_ref().map(|place| place.file().to_owned()),
                line: place.as_ref().map(|place| place.line()),
            },
            Cause::Failure { word, code } => CauseOut::Failure {
                word: (*word).to_owned(),
                code: *code,
            },
        }
    }
}

#[derive(Debug, uniffi::Record)]
#[uniffi(name = "Report")]
pub struct ReportOut {
    pub call: String,
    pub cause: CauseOut,
}

impl From<&Report> for ReportOut {
    fn from(report: &Report) -> Self {
        ReportOut {
            call: report.call().as_str().to_owned(),
            cause: CauseOut::from(report.cause()),
        }
    }
}

// What a call throws that can answer no turn, since it makes what the turns are asked of.
#[derive(Debug, uniffi::Error)]
#[uniffi(name = "FailedCall")]
pub enum FailureOut {
    NotOpened { report: ReportOut },
}

impl fmt::Display for FailureOut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FailureOut::NotOpened { report } => write!(formatter, "{} failed", report.call),
        }
    }
}

impl Error for FailureOut {}

impl From<&Report> for FailureOut {
    fn from(report: &Report) -> Self {
        FailureOut::NotOpened {
            report: ReportOut::from(report),
        }
    }
}
