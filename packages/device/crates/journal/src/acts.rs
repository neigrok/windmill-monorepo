use device_kit::acts::Undrafted;
use product_journal::day::Day;
use product_journal::errors::Violation;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{Drafted, WritingDesk, WritingFunction};

use crate::drawn::JournalScope;
use crate::edit::PageEdit;
use crate::held::HeldDay;
use crate::talk::spoken_save::SpokenSave;

// What a person did to one page.
#[derive(Clone)]
pub enum PageAct {
    // The page saved as its editor holds it, on the day its words were typed.
    Save(PageEdit),
    Delete(Day),
    // What a take heard, and how far it has come.
    Speak(SpokenSave),
}

impl WritingFunction for PageAct {
    type Answer = Result<(), Undrafted<Violation, Violation>>;

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<Self::Answer>, TurnError> {
        let day = match &self {
            PageAct::Save(edit) => edit.typed().day(),
            PageAct::Delete(day) => *day,
            PageAct::Speak(save) => save.day(),
        };
        let held = match HeldDay::read(desk.store(), day)? {
            Ok(held) => held,
            Err(violation) => return Ok(Drafted::new(Err(Undrafted::Unreadable(violation)), None)),
        };

        let drafted = match &self {
            PageAct::Save(edit) => held.draft(edit),
            PageAct::Delete(_) => held.deletion(),
            PageAct::Speak(save) => save.draft(&held),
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
