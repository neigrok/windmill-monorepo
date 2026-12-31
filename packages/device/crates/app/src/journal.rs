use device_account::phone_file::PhoneFile;
use device_journal::acts::PageAct;
use device_journal::edit::PageEdit;
use device_journal::journal::Journal;
use device_journal::room::Room;
use device_kit::acts::{Acted, Held};
use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use product_journal::day::Day;
use product_journal::errors::Violation;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::function::WritePlan;

use crate::device::Device;
use crate::door::{Opened, Performs, Product, Synced};
use crate::report::CallName;
use crate::turn::{Answer, Lane, Turn};

impl Opened for Journal {
    const OPENING: CallName = CallName::new("journal.open");
    const SETTING_ASIDE: CallName = CallName::new("journal.set_aside");
    const FILES: &'static str = "journal";

    fn open(place: &DataPlace, presence: Presence) -> Result<Journal, StoreError> {
        Journal::new(place, presence)
    }
}

impl Product for Journal {
    type Unreadable = Violation;

    const LANE: Lane = Lane::Journal;
    const UNREADABLE: &'static str = "journal.unreadable";

    fn has_forgotten(&self) -> bool {
        self.store().has_forgotten()
    }
}

impl Synced for Journal {
    const SYNCING: CallName = CallName::new("journal.sync");

    fn store(&self) -> &ProductStore {
        self.store()
    }
}

impl Performs<PageAct> for Journal {
    type Made = ();
    type Refused = Violation;

    fn perform(
        &self,
        plan: WritePlan,
        act: PageAct,
    ) -> Result<Acted<Violation, Violation>, StoreError> {
        self.act(plan, act)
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
    fn edit(&self, room: &Room) -> Result<PageEdit, Violation> {
        let shown = room.page(self.day);
        let typed = shown.with_body(self.words.to_owned())?;
        let typed_over = shown.with_joined_body(self.typed_over.to_owned());

        Ok(PageEdit::new(typed, typed_over))
    }
}

impl Device {
    // The journal as it stands, or none where it could not be read.
    pub fn journal_room(&self) -> (Option<Held<Room>>, Turn) {
        self.journal.read(CallName::new("journal.room"), |journal| {
            Ok(journal.room()?.into_parts().0.ok())
        })
    }

    // Whether the journal offers to keep its pages in an account, which whoever has one is not offered. A phone that cannot say whether the offer was sent away does not make it.
    pub fn offers_keep(&self, room: &Held<Room>) -> (bool, Turn) {
        let seat = room.binding().filter(|binding| binding.account().is_none());
        let Some(seat) = seat.filter(|_| room.shown().offers_keep(false)) else {
            return (false, Turn::default());
        };

        let call = CallName::new("phone.keep_declined");
        let (is_declined, asked) =
            self.phone.ask(call, |phone| phone.is_keep_declined(seat.handle().as_str()));

        (room.shown().offers_keep(is_declined.unwrap_or(true)), asked)
    }

    // The person sent that offer away. Whoever begins a journal on this phone after them is made it anew.
    pub fn decline_keep(&self, room: &Held<Room>) -> Turn {
        let Some(seat) = room.binding() else {
            return Turn::default();
        };

        let call = CallName::new("phone.decline_keep");
        self.phone.ask(call, |phone| phone.decline_keep(seat.handle().as_str())).1
    }

    // Whether the journal opens with the ink note. A phone that cannot say whether it was shown does not show it.
    pub fn shows_ink(&self, room: &Held<Room>) -> (bool, Turn) {
        if !room.shown().shows_ink(false) {
            return (false, Turn::default());
        }

        let call = CallName::new("phone.ink_shown");
        let (was_shown, asked) = self.phone.ask(call, PhoneFile::is_ink_shown);

        (room.shown().shows_ink(was_shown.unwrap_or(true)), asked)
    }

    // It stands before the person, and is not shown on this phone again.
    pub fn keep_ink_shown(&self) -> Turn {
        let call = CallName::new("phone.keep_ink_shown");
        self.phone.ask(call, PhoneFile::keep_ink_shown).1
    }

    // Whether the phone shows its first echoes now. One that cannot say so introduces none.
    pub fn introduce_echoes(&self) -> (bool, Turn) {
        let call = CallName::new("phone.introduce_echoes");
        let (are_first, turn) = self.phone.ask(call, PhoneFile::introduce_echoes);

        (are_first.unwrap_or_default(), turn)
    }

    // A page is saved to the journal its room was read from, and to no other.
    pub fn save_page(&self, room: &Held<Room>, typed: TypedPage<'_>) -> Answer<Violation> {
        let plan = WritePlan::new(room.binding().cloned(), self.clock.now());

        self.journal.act(CallName::new("journal.save_page"), plan, || {
            typed.edit(room.shown()).map(PageAct::Save)
        })
    }

    pub fn delete_page(&self, room: &Held<Room>, day: Day) -> Answer<Violation> {
        let plan = WritePlan::new(room.binding().cloned(), self.clock.now());

        self.journal.act(CallName::new("journal.delete_page"), plan, || {
            Ok(PageAct::Delete(day))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use product_journal::errors::{Breach, Field};
    use product_journal::page::Page;
    use sync_core::id::AccountId;
    use sync_replica_sqlite::asked::AskedRequest;

    use super::*;
    use crate::device::DeviceStart;
    use crate::report::{Cause, Report};
    use crate::turn::End;

    struct Phone {
        root: PathBuf,
        device: Device,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();

            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", tables);
            let device = Device::new(&DataPlace::new(&root, &root), &start);
            Phone { root, device }
        }

        fn room(&self) -> Held<Room> {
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
        let changed = Turn::written(Lane::Journal);

        let saved = phone.device.save_page(&phone.room(), typed);
        assert_eq!(saved, Answer::new(End::Done(()), changed.clone()));
        assert_eq!(phone.room().shown().page(day).document().body(), "Big task");

        let again = phone.device.save_page(&phone.room(), typed);
        assert_eq!(again, Answer::new(End::Done(()), Turn::default()));

        let deleted = phone.device.delete_page(&phone.room(), day);
        assert_eq!(deleted, Answer::new(End::Done(()), changed));
        assert_eq!(phone.room().shown().page(day), Page::empty(day));
    }

    #[test]
    fn an_account_is_offered_from_the_first_page_on_until_that_is_declined() {
        let phone = Phone::new("keep");
        let offered = || phone.device.offers_keep(&phone.room());
        assert_eq!(offered(), (false, Turn::default()));

        let day = Day::new("2026-10-04").unwrap();
        phone.device.save_page(&phone.room(), TypedPage::new(day, "Big task", ""));
        assert_eq!(offered(), (true, Turn::default()));

        assert_eq!(phone.device.decline_keep(&phone.room()), Turn::default());
        assert_eq!(offered(), (false, Turn::default()));
    }

    #[test]
    fn whoever_has_an_account_is_not_offered_one() {
        let phone = Phone::new("kept");
        let day = Day::new("2026-10-04").unwrap();
        phone.device.save_page(&phone.room(), TypedPage::new(day, "Big task", ""));

        let sign_in = || AskedRequest::SignIn {
            account: AccountId::new("John Doe").unwrap(),
            holds_records: Default::default(),
            answers: Default::default(),
            asks: false,
        };
        let journal = Journal::new(
            &DataPlace::new(&phone.root, &phone.root),
            Presence::new(true),
        );
        journal.unwrap().store().change_account(sign_in).unwrap();

        let room = phone.room();
        assert_eq!(room.shown().page(day).document().body(), "Big task");
        assert_eq!(phone.device.offers_keep(&room), (false, Turn::default()));
    }

    #[test]
    fn a_phone_shows_how_to_begin_once_and_to_nobody_who_has_begun() {
        let phone = Phone::new("ink");
        let shows_ink = || phone.device.shows_ink(&phone.room());
        assert_eq!(shows_ink(), (true, Turn::default()));

        assert_eq!(phone.device.keep_ink_shown(), Turn::default());
        assert_eq!(shows_ink(), (false, Turn::default()));

        let begun = Phone::new("ink_begun");
        let day = Day::new("2026-10-04").unwrap();
        begun.device.save_page(&begun.room(), TypedPage::new(day, "Big task", ""));
        assert_eq!(
            begun.device.shows_ink(&begun.room()),
            (false, Turn::default())
        );
    }

    #[test]
    fn a_phone_that_cannot_say_what_it_was_asked_offers_no_account_and_shows_no_way_to_begin() {
        let root = env::temp_dir().join(format!("app_keep_unknown_{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        let place = DataPlace::new(&root, &root);
        fs::write(
            place.made_store("phone").unwrap(),
            "Original entity ".repeat(100),
        )
        .unwrap();
        let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", &root);
        let phone = Phone {
            device: Device::new(&place, &start),
            root,
        };

        assert!(phone.room().shown().shows_ink(false));
        assert!(!phone.device.shows_ink(&phone.room()).0);

        let day = Day::new("2026-10-04").unwrap();
        phone.device.save_page(&phone.room(), TypedPage::new(day, "Big task", ""));
        assert!(phone.room().shown().offers_keep(false));
        assert!(!phone.device.offers_keep(&phone.room()).0);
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
        let end = End::Refused(Violation::new(Field::Body, breach));
        assert_eq!(refused, Answer::new(end, Turn::default()));
        assert_eq!(phone.room().shown().page(day).document().body(), "Big task");
    }

    #[test]
    fn a_page_for_a_journal_that_does_not_open_is_not_written_and_is_saved_once_it_opens() {
        let phone = Phone::new("shut");
        let other = Phone::new("shut_other");
        let day = Day::new("2026-10-04").unwrap();
        let typed = TypedPage::new(day, "Big task", "");
        let room = other.room();
        let file = DataPlace::new(&phone.root, &phone.root).store("journal");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "no store, and more of it than a header holds, so that SQLite reads it, which takes a hundred bytes").unwrap();

        let shut = phone.device.save_page(&room, typed);
        let cause = Cause::Failure {
            word: "store.damaged",
            code: Some(26),
        };
        let report = Report::new(CallName::new("journal.open"), cause);
        let turn = Turn::default().with_report(report);
        assert_eq!(shut, Answer::new(End::NotWritten, turn));

        fs::remove_file(&file).unwrap();
        let saved = phone.device.save_page(&phone.room(), typed);
        assert_eq!(saved.end(), &End::Done(()));
        assert_eq!(phone.room().shown().page(day).document().body(), "Big task");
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
        assert_eq!(answer, Answer::new(End::NotWritten, turn));
        assert_eq!(phone.room().shown().page(day), Page::empty(day));
    }
}
