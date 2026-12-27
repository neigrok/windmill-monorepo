use crate::report::Report;

// A store that a call wrote, or may have written: whatever is shown of it is to be read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    Journal,
    Gym,
    Roadmap,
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

    // The turn of a call that was two: what both of them met is told once.
    pub fn followed_by(mut self, next: Turn) -> Turn {
        let changed = next.changed.into_iter().filter(|next| !self.changed.contains(next));
        let changed: Vec<Changed> = changed.collect();
        self.changed.extend(changed);

        let reports = next.reports.into_iter().filter(|next| !self.reports.contains(next));
        let reports: Vec<Report> = reports.collect();
        self.reports.extend(reports);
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
pub enum End<R, M = ()> {
    Done(M),
    Refused(R),
    NotWritten,
    // The phone could not tell whether it was written. The store, read again, shows it.
    NotKnown,
}

#[derive(Debug, PartialEq)]
pub struct Answer<R, M = ()> {
    end: End<R, M>,
    turn: Turn,
}

impl<R, M> Answer<R, M> {
    pub fn new(end: End<R, M>, turn: Turn) -> Answer<R, M> {
        Answer { end, turn }
    }

    pub fn end(&self) -> &End<R, M> {
        &self.end
    }

    pub fn turn(&self) -> &Turn {
        &self.turn
    }
}
