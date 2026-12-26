use device_app::report::Report;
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

// The file and line are absent where the panic named no place.
#[derive(uniffi::Record)]
#[uniffi(name = "Report")]
pub struct ReportOut {
    pub call: String,
    pub file: Option<String>,
    pub line: Option<u32>,
}

impl From<&Report> for ReportOut {
    fn from(report: &Report) -> Self {
        ReportOut {
            call: report.call().as_str().to_owned(),
            file: report.place().map(|place| place.file().to_owned()),
            line: report.place().map(|place| place.line()),
        }
    }
}
