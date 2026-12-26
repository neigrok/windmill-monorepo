use crate::report::Report;

// What came of a call, and what whoever made it does next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    reports: Vec<Report>,
}

impl Turn {
    pub fn reports(&self) -> &[Report] {
        &self.reports
    }

    pub fn with_report(mut self, report: Report) -> Turn {
        self.reports.push(report);
        self
    }
}

impl From<Result<Turn, Report>> for Turn {
    fn from(answered: Result<Turn, Report>) -> Self {
        match answered {
            Ok(turn) => turn,
            Err(report) => Turn::default().with_report(report),
        }
    }
}
