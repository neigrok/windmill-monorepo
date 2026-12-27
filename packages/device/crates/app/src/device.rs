use device_journal::journal::Journal;
use device_kit::store::DataPlace;
use sync_replica::instance::presence::Presence;

use crate::entry::Entry;
use crate::report::{CallName, Cause, Report};
use crate::turn::Turn;

// A phone's app below its screens. No step of its stores is built yet, so none stands undone.
pub struct Device {
    entry: Entry,
    journal: Journal,
}

impl Device {
    // Opens the stores, whose folders and whether anybody is present the phone alone knows. One that does not open is left as it is.
    pub fn new(place: &DataPlace, presence: Presence) -> Result<Device, Report> {
        let call = CallName::new("device.new");
        let entry = Entry::new();
        let opened = entry.run(call, || Journal::new(place, presence))?;
        let journal = opened.map_err(|error| Report::new(call, Cause::from(&error)))?;

        Ok(Device { entry, journal })
    }

    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    pub fn step(&self) -> Turn {
        Turn::from(self.entry.run(CallName::new("device.step"), Turn::default))
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::{env, fs, process};

    use device_kit::errors::StoreError;
    use sync_replica::clock::ClockReading;
    use sync_replica::model::replica_meta::Binding;
    use sync_replica::queries::binding::BindingQuery;
    use sync_replica_sqlite::errors::{CallError, Stop, TurnError};
    use sync_replica_sqlite::function::{
        Drafted, LentStore, ReadingFunction, WritePlan, WritingDesk, WritingFunction,
    };

    use super::*;

    // The two folders of a new phone, under one of the test's own that goes with it.
    struct Phone {
        root: PathBuf,
        place: DataPlace,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("device_{test}_{}", process::id()));
            let [backed_up, left_out] = ["backed_up", "left_out"].map(|folder| root.join(folder));
            fs::create_dir_all(&backed_up).unwrap();
            fs::create_dir_all(&left_out).unwrap();

            let place = DataPlace::new(&backed_up, &left_out);
            Phone { root, place }
        }

        fn open(&self) -> Result<Device, Report> {
            Device::new(&self.place, Presence::new(true))
        }

        fn guard(&self) -> String {
            fs::read_to_string(self.place.guard("journal")).unwrap()
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    struct WhoseItIs;

    impl ReadingFunction for WhoseItIs {
        type Answer = Option<Binding>;

        fn run(self, store: &mut LentStore<'_, '_>) -> Result<Option<Binding>, TurnError> {
            store.read(&BindingQuery)
        }
    }

    enum Act {
        Panics,
        WritesNothing,
    }

    impl WritingFunction for Act {
        type Answer = ();

        fn run(self, _: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
            match self {
                Act::Panics => panic!("a page of John Doe's journal"),
                Act::WritesNothing => Ok(Drafted::new((), None)),
            }
        }
    }

    impl Device {
        fn whose(&self) -> Option<Binding> {
            self.journal.store().read(WhoseItIs).unwrap().into_parts().0
        }

        fn act(
            &self,
            planned: &Option<Binding>,
            act: Act,
        ) -> Result<Result<(), StoreError>, Report> {
            let moment = ClockReading::new(5000, 1000, "first boot");
            let plan = WritePlan::new(planned.clone(), moment);
            let call = CallName::new("journal.act");
            self.entry.run(call, || self.journal.store().write(plan, act).map(|_| ()))
        }
    }

    #[test]
    fn a_store_goes_on_as_it_was_and_one_whose_guard_is_not_there_is_given_another() {
        let phone = Phone::new("guard");
        let made = phone.open().unwrap().whose();
        let guard = phone.guard();

        let opened_again = phone.open().unwrap().whose();
        assert!(made.is_some());
        assert_eq!(opened_again, made);
        assert_eq!(phone.guard(), guard);

        // A restored store takes a new name to the server and stays the same on the phone.
        fs::remove_file(phone.place.guard("journal")).unwrap();
        let restored = phone.open().unwrap().whose();
        assert_eq!(restored, made);
        assert_ne!(phone.guard(), guard);
    }

    // Beside the backed-up store the guard would be restored with it, and a copy would pass for the first.
    #[test]
    fn a_store_lies_where_the_backup_copies_and_its_guard_where_none_does() {
        let phone = Phone::new("folders");
        let device = phone.open().unwrap();
        drop(device);

        let held = ["backed_up", "left_out"].map(|folder| {
            let held = fs::read_dir(phone.root.join(folder)).unwrap();
            let held = held.map(|file| file.unwrap().file_name().into_string().unwrap());
            held.collect::<Vec<_>>()
        });
        assert_eq!(held, [["journal.db"], ["journal.guard"]]);
    }

    #[test]
    fn a_guard_that_cannot_be_read_is_a_failure_and_one_that_is_no_text_is_replaced() {
        let phone = Phone::new("unread_guard");
        let whose = phone.open().unwrap().whose();
        let file = phone.place.guard("journal");

        fs::write(&file, [0xff, 0xfe]).unwrap();
        assert_eq!(phone.open().unwrap().whose(), whose);
        let guard = phone.guard();

        fs::set_permissions(&file, Permissions::from_mode(0o000)).unwrap();

        let told = phone.open().err().unwrap();
        let cause = Cause::Failure {
            word: "store.guard",
            code: None,
        };
        assert_eq!(told, Report::new(CallName::new("device.new"), cause));

        fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
        assert_eq!(phone.guard(), guard);
    }

    #[test]
    fn a_call_that_panics_is_told_the_next_one_is_answered_and_a_second_in_a_row_stops_the_store() {
        let phone = Phone::new("panics");
        let device = phone.open().unwrap();
        let whose = device.whose();

        let told = device.act(&whose, Act::Panics).unwrap_err();
        assert_eq!(told.call(), CallName::new("journal.act"));
        assert!(
            matches!(told.cause(), Cause::Panic(Some(place)) if place.file().ends_with("device.rs"))
        );
        assert_eq!(device.act(&whose, Act::WritesNothing), Ok(Ok(())));
        assert_eq!(device.whose(), whose);

        let stopped = StoreError::Call(CallError::Stopped(Stop::Panicked));
        assert!(device.act(&whose, Act::Panics).is_err());
        assert!(device.act(&whose, Act::Panics).is_err());
        assert_eq!(device.act(&whose, Act::WritesNothing), Ok(Err(stopped)));
        assert_eq!(phone.open().unwrap().whose(), whose);
    }

    #[test]
    fn a_file_that_is_no_store_is_told_and_left_as_it_was() {
        let phone = Phone::new("no_store");
        let file = phone.place.store("journal");
        fs::write(&file, "a page of John Doe's journal, and more of it than a header holds, so that SQLite reads it").unwrap();
        let before = fs::read(&file).unwrap();

        let told = phone.open().err().unwrap();
        let cause = Cause::Failure {
            word: "store.damaged",
            code: Some(26),
        };
        assert_eq!(told, Report::new(CallName::new("device.new"), cause));
        assert_eq!(fs::read(&file).unwrap(), before);
    }
}
