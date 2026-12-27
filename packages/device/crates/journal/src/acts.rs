use device_kit::watch::{Watch, Written};
use product_journal::day::Day;
use product_journal::errors::Violation;
use sync_replica::outcome::{CommitAnswer, DecidedAnswer, LocalRefusal};
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{Drafted, WritingDesk, WritingFunction};

use crate::drawn::JournalScope;
use crate::edit::PageEdit;
use crate::held::HeldDay;

// Why nothing was drafted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undrafted {
    // The page would break a rule of its own once the edit is in it.
    Refused(Violation),
    // What the store holds of the day is no page this build knows.
    Unreadable(Violation),
}

#[derive(Clone, Debug, PartialEq)]
pub enum JournalOutcome {
    // It stands in the store, or stood there already.
    Done,
    Refused(Violation),
    // The phone's own replica took it for more than it may send.
    NotTaken(LocalRefusal),
    Unreadable(Violation),
}

// An act that the store has answered.
#[derive(Debug)]
pub struct Acted(Written<Result<(), Undrafted>>);

impl Acted {
    pub fn new(written: Written<Result<(), Undrafted>>) -> Acted {
        Acted(written)
    }

    pub fn outcome(&self) -> JournalOutcome {
        match self.0.answer() {
            Err(Undrafted::Refused(violation)) => return JournalOutcome::Refused(*violation),
            Err(Undrafted::Unreadable(violation)) => return JournalOutcome::Unreadable(*violation),
            Ok(()) => {}
        }

        let answer = self.0.decided().and_then(|decided| decided.answer());
        if let Some(DecidedAnswer::Commit(CommitAnswer::Refused(refusal))) = answer {
            return JournalOutcome::NotTaken(refusal.clone());
        }

        JournalOutcome::Done
    }

    pub fn has_written(&self) -> bool {
        self.0.decided().is_some()
    }

    pub fn outdates(&self, watch: &Watch) -> bool {
        self.0.outdates(watch)
    }
}

// What a person did to one page.
pub enum PageAct {
    // The page saved as its editor holds it, on the day its words were typed.
    Save(PageEdit),
    Delete(Day),
}

impl WritingFunction for PageAct {
    type Answer = Result<(), Undrafted>;

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<Self::Answer>, TurnError> {
        let day = match &self {
            PageAct::Save(edit) => edit.typed().day(),
            PageAct::Delete(day) => *day,
        };
        let held = match HeldDay::read(desk.store(), day)? {
            Ok(held) => held,
            Err(violation) => return Ok(Drafted::new(Err(Undrafted::Unreadable(violation)), None)),
        };

        let drafted = match &self {
            PageAct::Save(edit) => held.draft(edit),
            PageAct::Delete(_) => held.deletion(),
        };
        let draft = match drafted {
            Ok(Some(draft)) => draft,
            Ok(None) => return Ok(Drafted::new(Ok(()), None)),
            Err(violation) => return Ok(Drafted::new(Err(Undrafted::Refused(violation)), None)),
        };

        let journal = JournalScope::new()?;
        let gesture = draft.gesture(desk.store().registry(), journal.scope())?;
        Ok(Drafted::new(Ok(()), Some(gesture)))
    }
}
