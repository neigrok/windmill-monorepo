use std::error::Error;
use std::fmt;

use device_app::entry::Entry;
use device_app::report::{CallName, Cause, Report};
use device_app::turn::{Changed, Turn};

#[derive(uniffi::Enum)]
#[uniffi(name = "Changed")]
pub enum ChangedOut {
    Journal,
}

impl From<&Changed> for ChangedOut {
    fn from(changed: &Changed) -> Self {
        match changed {
            Changed::Journal => ChangedOut::Journal,
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "Turn")]
pub struct TurnOut {
    pub changed: Vec<ChangedOut>,
    pub reports: Vec<ReportOut>,
}

impl From<&Turn> for TurnOut {
    fn from(turn: &Turn) -> Self {
        TurnOut {
            changed: turn.changed().iter().map(ChangedOut::from).collect(),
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

// What a call throws that can answer no turn: it makes what the turns are asked of, or hands over a part of a picture.
#[derive(Debug, uniffi::Error)]
#[uniffi(name = "FailedCall")]
pub enum FailureOut {
    NotOpened { report: ReportOut },
    NotRead { report: ReportOut },
}

impl fmt::Display for FailureOut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FailureOut::NotOpened { report } | FailureOut::NotRead { report } => {
                write!(formatter, "{} failed", report.call)
            }
        }
    }
}

impl Error for FailureOut {}

impl FailureOut {
    pub fn not_opened(report: &Report) -> FailureOut {
        FailureOut::NotOpened {
            report: ReportOut::from(report),
        }
    }

    // A part of a picture, handed over inside the entry like any call.
    pub fn or_read<Part>(
        call: &'static str,
        read: impl FnOnce() -> Part,
    ) -> Result<Part, FailureOut> {
        let handed = Entry::new().run(CallName::new(call), read);

        handed.map_err(|report| FailureOut::NotRead {
            report: ReportOut::from(&report),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_while_a_picture_is_read_names_the_call_and_quotes_nobody() {
        let words = String::from("Big task");

        let failed = FailureOut::or_read("journal.page", || {
            words.parse::<u32>().expect(&words);
        });

        let failed = failed.unwrap_err();
        assert_eq!(failed.to_string(), "journal.page failed");
        assert!(!format!("{failed:?}").contains("Big task"));
    }
}
