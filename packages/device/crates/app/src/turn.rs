use crate::report::Report;

// A store that a call wrote, or may have written: whatever is shown of it is to be read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    Journal,
}

// What came of a call, and what whoever made it does next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    changed: Vec<Changed>,
    reports: Vec<Report>,
}

impl Turn {
    pub fn reports(&self) -> &[Report] {
        &self.reports
    }

    pub fn changed(&self) -> &[Changed] {
        &self.changed
    }

    pub fn with_change(mut self, changed: Changed) -> Turn {
        self.changed.push(changed);
        self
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
