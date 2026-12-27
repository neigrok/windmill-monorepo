use crate::report::Report;

// A store that a call wrote, or may have written: whatever is shown of it is to be read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    Journal,
    Gym,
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
        if !self.changed.contains(&changed) {
            self.changed.push(changed);
        }
        self
    }

    // Of two calls that came to one act.
    pub fn followed_by(self, next: &Turn) -> Turn {
        let changed = next.changed.iter().copied().fold(self, Turn::with_change);

        next.reports.iter().cloned().fold(changed, Turn::with_report)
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

// How an act ended for the person who did it.
#[derive(Clone, Debug, PartialEq)]
pub enum End<R> {
    Done,
    Refused(R),
    NotWritten,
    // The phone could not tell whether it was written. The store, read again, shows it.
    NotKnown,
}

#[derive(Debug, PartialEq)]
pub struct Answer<R> {
    end: End<R>,
    turn: Turn,
}

impl<R> Answer<R> {
    pub fn new(end: End<R>, turn: Turn) -> Answer<R> {
        Answer { end, turn }
    }

    pub fn end(&self) -> &End<R> {
        &self.end
    }

    pub fn turn(&self) -> &Turn {
        &self.turn
    }
}
