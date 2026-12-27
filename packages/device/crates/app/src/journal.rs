use device_journal::acts::{Acted, JournalOutcome, PageAct};
use device_journal::edit::PageEdit;
use device_journal::room::HeldRoom;
use device_kit::errors::{StoreError, WriteEnd};
use product_journal::day::Day;
use product_journal::errors::Violation;
use sync_replica_sqlite::function::WritePlan;

use crate::device::Device;
use crate::report::{CallName, Cause, Report};
use crate::turn::{Changed, Turn};

// How an act on the journal ended for the person who did it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalEnd {
    Done,
    Refused(Violation),
    NotWritten,
    // The phone could not tell whether it was written. The room, read again, shows it.
    NotKnown,
}

#[derive(Debug, PartialEq, Eq)]
pub struct JournalAnswer {
    end: JournalEnd,
    turn: Turn,
}

impl JournalAnswer {
    pub fn new(end: JournalEnd, turn: Turn) -> JournalAnswer {
        JournalAnswer { end, turn }
    }

    pub fn end(&self) -> JournalEnd {
        self.end
    }

    pub fn turn(&self) -> &Turn {
        &self.turn
    }
}

// A page as a person left it: its words, and those they were typed over.
#[derive(Clone, Copy, Debug)]
pub struct TypedPage<'w> {
    day: Day,
    words: &'w str,
    typed_over: &'w str,
}

impl<'w> TypedPage<'w> {
    pub fn new(day: Day, words: &'w str, typed_over: &'w str) -> TypedPage<'w> {
        TypedPage {
            day,
            words,
            typed_over,
        }
    }

    // What the room shows of the day beside its words, its answers, is no part of what was typed.
    fn edit(&self, room: &HeldRoom) -> Result<PageEdit, Violation> {
        let shown = room.room().page(self.day);
        let typed = shown.with_body(self.words.to_owned())?;
        let typed_over = shown.with_body(self.typed_over.to_owned())?;

        Ok(PageEdit::new(typed, typed_over))
    }
}

impl Device {
    // The journal as it stands, or none where it could not be read.
    pub fn journal_room(&self) -> (Option<HeldRoom>, Turn) {
        let call = CallName::new("journal.room");
        let observed = match self.entry.run(call, || self.journal.room()) {
            Ok(Ok(observed)) => observed,
            Ok(Err(error)) => return (None, Device::told(call, &error)),
            Err(report) => return (None, Turn::default().with_report(report)),
        };

        match observed.into_parts().0 {
            Ok(room) => (Some(room), Turn::default()),
            Err(_) => (None, Turn::default().with_report(Device::unreadable(call))),
        }
    }

    // A page is saved to the journal its room was read from, and to no other.
    pub fn save_page(&self, room: &HeldRoom, typed: TypedPage<'_>) -> JournalAnswer {
        self.act(CallName::new("journal.save_page"), room, || {
            typed.edit(room).map(PageAct::Save)
        })
    }

    pub fn delete_page(&self, room: &HeldRoom, day: Day) -> JournalAnswer {
        self.act(CallName::new("journal.delete_page"), room, || {
            Ok(PageAct::Delete(day))
        })
    }

    fn act(
        &self,
        call: CallName,
        room: &HeldRoom,
        asked: impl FnOnce() -> Result<PageAct, Violation>,
    ) -> JournalAnswer {
        let plan = WritePlan::new(room.binding().cloned(), self.clock.now());
        let answered = self.entry.run(call, || asked().map(|act| self.journal.act(plan, act)));

        match answered {
            Ok(Ok(Ok(acted))) => Device::ended(call, &acted),
            Ok(Ok(Err(error))) => Device::failed(call, &error),
            Ok(Err(violation)) => {
                JournalAnswer::new(JournalEnd::Refused(violation), Turn::default())
            }
            Err(report) => {
                JournalAnswer::new(JournalEnd::NotWritten, Turn::default().with_report(report))
            }
        }
    }

    fn ended(call: CallName, acted: &Acted) -> JournalAnswer {
        match acted.outcome() {
            JournalOutcome::Done if acted.has_written() => {
                let turn = Turn::default().with_change(Changed::Journal);
                JournalAnswer::new(JournalEnd::Done, turn)
            }
            JournalOutcome::Done => JournalAnswer::new(JournalEnd::Done, Turn::default()),
            JournalOutcome::Refused(violation) => {
                JournalAnswer::new(JournalEnd::Refused(violation), Turn::default())
            }
            JournalOutcome::NotTaken(refusal) => {
                let cause = Cause::Failure {
                    word: refusal.code(),
                    code: None,
                };
                let turn = Turn::default().with_report(Report::new(call, cause));
                JournalAnswer::new(JournalEnd::NotWritten, turn)
            }
            JournalOutcome::Unreadable(_) => {
                let turn = Turn::default().with_report(Device::unreadable(call));
                JournalAnswer::new(JournalEnd::NotWritten, turn)
            }
        }
    }

    fn failed(call: CallName, error: &StoreError) -> JournalAnswer {
        let turn = Device::told(call, error);

        match error.write_end() {
            WriteEnd::NotWritten => JournalAnswer::new(JournalEnd::NotWritten, turn),
            WriteEnd::NotKnown => {
                JournalAnswer::new(JournalEnd::NotKnown, turn.with_change(Changed::Journal))
            }
        }
    }

    fn told(call: CallName, error: &StoreError) -> Turn {
        if !error.is_reported() {
            return Turn::default();
        }

        Turn::default().with_report(Report::new(call, Cause::from(error)))
    }

    // Which rule a stored record breaks would say something of it, so that it breaks one is all that is told.
    fn unreadable(call: CallName) -> Report {
        let cause = Cause::Failure {
            word: "journal.unreadable",
            code: None,
        };
        Report::new(call, cause)
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_kit::store::DataPlace;
    use product_journal::errors::{Breach, Field};
    use product_journal::page::Page;
    use sync_replica::instance::presence::Presence;
    use sync_replica_sqlite::errors::{CallError, FileFault};

    use super::*;
    use crate::device::DeviceStart;

    struct Phone {
        root: PathBuf,
        device: Device,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();

            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", tables);
            let device = Device::new(&DataPlace::new(&root, &root), &start).unwrap();
            Phone { root, device }
        }

        fn room(&self) -> HeldRoom {
            let (room, turn) = self.device.journal_room();
            assert_eq!(turn, Turn::default());
            room.unwrap()
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_save_that_wrote_says_what_changed_and_one_that_did_not_says_nothing() {
        let phone = Phone::new("changed");
        let day = Day::new("2026-10-04").unwrap();
        let typed = TypedPage::new(day, "Big task", "");
        let changed = Turn::default().with_change(Changed::Journal);

        let saved = phone.device.save_page(&phone.room(), typed);
        assert_eq!(saved, JournalAnswer::new(JournalEnd::Done, changed.clone()));
        assert_eq!(phone.room().room().page(day).document().body(), "Big task");

        let again = phone.device.save_page(&phone.room(), typed);
        assert_eq!(again, JournalAnswer::new(JournalEnd::Done, Turn::default()));

        let deleted = phone.device.delete_page(&phone.room(), day);
        assert_eq!(deleted, JournalAnswer::new(JournalEnd::Done, changed));
        assert_eq!(phone.room().room().page(day), Page::empty(day));
    }

    #[test]
    fn a_page_too_long_is_refused_and_the_one_before_it_stands() {
        let phone = Phone::new("too_long");
        let day = Day::new("2026-10-04").unwrap();
        phone.device.save_page(&phone.room(), TypedPage::new(day, "Big task", ""));

        let long = "a".repeat(Page::MAX_BODY_BYTES + 1);
        let refused = phone.device.save_page(&phone.room(), TypedPage::new(day, &long, "Big task"));
        let breach = Breach::TooLong {
            max: Page::MAX_BODY_BYTES,
            measured: Page::MAX_BODY_BYTES + 1,
        };
        let end = JournalEnd::Refused(Violation::new(Field::Body, breach));
        assert_eq!(refused, JournalAnswer::new(end, Turn::default()));
        assert_eq!(phone.room().room().page(day).document().body(), "Big task");
    }

    #[test]
    fn words_from_a_room_of_somebody_else_s_are_not_written_and_that_is_told() {
        let phone = Phone::new("whose");
        let other = Phone::new("whose_other");
        let day = Day::new("2026-10-04").unwrap();

        let answer = phone.device.save_page(&other.room(), TypedPage::new(day, "Big task", ""));
        let cause = Cause::Failure {
            word: "store.refused",
            code: None,
        };
        let report = Report::new(CallName::new("journal.save_page"), cause);
        let turn = Turn::default().with_report(report);
        assert_eq!(answer, JournalAnswer::new(JournalEnd::NotWritten, turn));
        assert_eq!(phone.room().room().page(day), Page::empty(day));
    }

    #[test]
    fn a_write_whose_end_is_not_known_has_the_journal_read_again() {
        let call = CallName::new("journal.save_page");
        let fault = FileFault::Failed { code: 10 };

        let answer = Device::failed(call, &StoreError::Call(CallError::Unsettled(fault)));

        let cause = Cause::Failure {
            word: "store.failed",
            code: Some(10),
        };
        let turn = Turn::default().with_report(Report::new(call, cause));
        let turn = turn.with_change(Changed::Journal);
        assert_eq!(answer, JournalAnswer::new(JournalEnd::NotKnown, turn));
    }
}
