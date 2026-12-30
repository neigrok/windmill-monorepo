use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use device_account::account_desk::AccountDesk;
use device_account::ai_exchange::AiExchange;
use device_account::event_post::EventPost;
use device_account::phone_file::PhoneFile;
use device_ai::passes::PassDesk;
use device_gym::gym::Gym;
use device_journal::journal::Journal;
use device_kit::clock::PhoneClock;
use device_kit::day::{EpochMillis, LocalDay};
use device_kit::errors::DayError;
use device_kit::store::DataPlace;
use device_kit::syncing::orders::{AskId, Heard};
use device_kit::zone::{Zone, ZoneTables};
use device_roadmap::roadmaps::Roadmaps;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;

use crate::coach_turn::{CoachDesk, PhoneConnection};
use crate::door::Door;
use crate::entry::Entry;
use crate::report::{CallName, Cause, Report};
use crate::talk::desk::TalkDesk;
use crate::turn::{Lane, Turn};

// What only the phone knows as its app starts.
#[derive(Clone, Debug)]
pub struct DeviceStart {
    // Whether a person is there, or the system woke the app alone.
    presence: Presence,
    // The phone's count of its own starts, which its clock that counts sleep begins anew with.
    boot: String,
    // The version of the app: a service that refuses one is asked again by the next.
    app_version: String,
    zone_tables: PathBuf,
}

impl DeviceStart {
    pub fn new(
        presence: Presence,
        boot: &str,
        app_version: &str,
        zone_tables: &Path,
    ) -> DeviceStart {
        DeviceStart {
            presence,
            boot: boot.to_owned(),
            app_version: app_version.to_owned(),
            zone_tables: zone_tables.to_owned(),
        }
    }
}

// A phone's app below its screens. Each product stands behind a door of its own, and so does what belongs to the phone, so one that is shut shuts no other.
pub struct Device {
    pub(crate) place: DataPlace,
    pub(crate) journal: Door<Journal>,
    pub(crate) gym: Door<Gym>,
    pub(crate) roadmap: Door<Roadmaps>,
    pub(crate) phone: Arc<Door<PhoneFile>>,
    // Locked through each change of account, so no two of them run at once.
    pub(crate) account: Mutex<AccountDesk>,
    pub(crate) events: Mutex<EventPost>,
    // Locked through each change of the answers about AI, so none is written over another.
    pub(crate) ai: Mutex<AiExchange>,
    // No store is asked while it is locked.
    pub(crate) passes: Arc<Mutex<PassDesk>>,
    // Locked after the account, and before any store.
    pub(crate) coach: Mutex<CoachDesk>,
    // As Coach is.
    pub(crate) talk: Mutex<TalkDesk>,
    pub(crate) connection: Arc<PhoneConnection>,
    pub(crate) clock: PhoneClock,
    pub(crate) entry: Entry,
    pub(crate) app_version: String,
    // Or why there are none, which `today` tells each time it is asked.
    zone_tables: Result<ZoneTables, Cause>,
}

impl Device {
    // Where the links lead that others are given and that Coach is told of.
    pub const APP_ORIGIN: &'static str = "https://windmill.works";

    // Opens no store, so nothing of a person's can keep it from being made.
    pub fn new(place: &DataPlace, start: &DeviceStart) -> Device {
        let entry = Entry::new();
        let opened = entry.run(CallName::new("device.new"), || {
            ZoneTables::open(&start.zone_tables)
        });
        let zone_tables = match opened {
            Ok(tables) => tables.map_err(Cause::from),
            Err(report) => Err(report.cause().clone()),
        };

        Device {
            place: place.clone(),
            journal: Door::new(place, start.presence),
            gym: Door::new(place, start.presence),
            roadmap: Door::new(place, start.presence),
            phone: Arc::new(Door::new(place, start.presence)),
            account: Mutex::new(AccountDesk::new()),
            events: Mutex::new(EventPost::new()),
            ai: Mutex::new(AiExchange::new()),
            passes: Arc::new(Mutex::new(PassDesk::new())),
            coach: Mutex::new(CoachDesk::default()),
            talk: Mutex::new(TalkDesk::default()),
            connection: Arc::new(PhoneConnection::new()),
            clock: PhoneClock::new(&start.boot),
            entry,
            app_version: start.app_version.clone(),
            zone_tables,
        }
    }

    // The day it is now where the phone is, or none where its tables do not say.
    pub fn today(&self, zone: &str) -> (Option<LocalDay>, Turn) {
        let now = self.clock.now();

        self.in_zone(CallName::new("device.today"), zone, |zone| {
            zone.day(EpochMillis::new(
                i64::try_from(now.wall()).unwrap_or(i64::MAX),
            ))
        })
    }

    // What is read by the calendar of a zone, or none where the tables do not say.
    pub(crate) fn in_zone<A>(
        &self,
        call: CallName,
        zone: &str,
        read: impl FnOnce(Zone) -> Result<A, DayError>,
    ) -> (Option<A>, Turn) {
        let told = self.entry.run(call, || {
            let tables = self.zone_tables.as_ref().map_err(Cause::clone)?;
            let zone = tables.zone(zone).map_err(Cause::from)?;
            read(zone).map_err(Cause::from)
        });

        match told {
            Ok(Ok(answer)) => (Some(answer), Turn::default()),
            Ok(Err(cause)) => (None, Turn::default().with_report(Report::new(call, cause))),
            Err(report) => (None, Turn::default().with_report(report)),
        }
    }

    // The phone's two clocks, which are read just before a request is sent and as its answer is in.
    pub fn moment(&self) -> ClockReading {
        self.clock.now()
    }

    // Reads an answer that came for a lane, which is then said to it. It takes no turn of the lane's, so a long one holds up nobody there.
    pub fn receive(
        &self,
        lane: Lane,
        ask: AskId,
        status: u16,
        body: Vec<u8>,
        sent_at: ClockReading,
        came_at: ClockReading,
    ) -> (Heard, Turn) {
        match lane {
            Lane::Journal => self.journal.receive(ask, status, body, sent_at, came_at),
            Lane::Gym => self.gym.receive(ask, status, body, sent_at, came_at),
            Lane::Roadmap => self.roadmap.receive(ask, status, body, sent_at, came_at),
        }
    }

    // What came from outside to the store of a lane, and the step it makes of it.
    pub fn hear(&self, lane: Lane, heard: Heard) -> Turn {
        self.connection.hear(&heard);

        self.sync(lane, Some(heard))
    }

    // The next step of a lane that has more to do.
    pub fn step(&self, lane: Lane) -> Turn {
        self.sync(lane, None)
    }

    // Ends the answers of Coach that a device left running and nobody will finish. Asked again and again while somebody looks at the app: an answer grows old by itself.
    pub fn end_abandoned_turns(&self, lane: Lane) -> Turn {
        match lane {
            Lane::Journal => Turn::default(),
            Lane::Gym => self.end_abandoned_gym_turns(),
            Lane::Roadmap => self.end_abandoned_roadmap_turns(),
        }
    }

    fn sync(&self, lane: Lane, heard: Option<Heard>) -> Turn {
        let now = self.clock.now();
        match lane {
            Lane::Journal => self.journal.step(heard, &self.app_version, &now),
            Lane::Gym => self.gym.step(heard, &self.app_version, &now),
            Lane::Roadmap => self.roadmap.step(heard, &self.app_version, &now),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::{env, fs, process};

    use sync_replica::clock::ClockReading;
    use sync_replica::model::replica_meta::Binding;
    use sync_replica::queries::binding::BindingQuery;
    use sync_replica_sqlite::errors::TurnError;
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

        fn open(&self) -> Device {
            let zone_tables = Path::new("/usr/share/zoneinfo");
            Device::new(
                &self.place,
                &DeviceStart::new(Presence::new(true), "first boot", "1.0.0", zone_tables),
            )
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

    #[derive(Clone)]
    struct WhoseItIs;

    impl ReadingFunction for WhoseItIs {
        type Answer = Option<Binding>;

        fn run(self, store: &mut LentStore<'_, '_>) -> Result<Option<Binding>, TurnError> {
            store.read(&BindingQuery)
        }
    }

    #[derive(Clone)]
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
            let call = CallName::new("journal.whose");
            let (observed, turn) =
                self.journal.ask(call, |journal| journal.store().read(WhoseItIs));
            assert_eq!(turn, Turn::default());
            observed.unwrap().into_parts().0
        }

        fn run_act(&self, planned: &Option<Binding>, act: Act) -> (Option<()>, Turn) {
            let moment = ClockReading::new(5000, 1000, "first boot");
            let plan = WritePlan::new(planned.clone(), moment);
            let call = CallName::new("journal.act");
            self.journal.ask(call, |journal| journal.store().write(plan, act).map(|_| ()))
        }

        // What is told as the journal does not open.
        fn journal_report(&self) -> Report {
            let (room, turn) = self.journal_room();
            assert!(room.is_none());
            let [report] = turn.reports() else {
                panic!("one report, and not {turn:?}");
            };
            report.clone()
        }
    }

    #[test]
    fn a_zone_that_the_tables_do_not_hold_is_told_and_no_day_is_guessed() {
        let phone = Phone::new("zones");
        let device = phone.open();

        let (day, turn) = device.today("Europe/Lisbon");
        assert!(day.is_some());
        assert_eq!(turn, Turn::default());

        let (day, turn) = device.today("Atlantis/Capital");
        let cause = Cause::Failure {
            word: "zone.unknown",
            code: None,
        };
        let report = Report::new(CallName::new("device.today"), cause);
        assert_eq!(day, None);
        assert_eq!(turn, Turn::default().with_report(report));
    }

    #[test]
    fn a_phone_whose_zone_tables_cannot_be_read_still_opens_its_journal() {
        let phone = Phone::new("no_tables");
        let missing = phone.root.join("missing");
        let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", &missing);

        let device = Device::new(&phone.place, &start);

        assert!(device.journal_room().0.is_some());
        let (day, turn) = device.today("Europe/Lisbon");
        assert_eq!(day, None);
        assert_eq!(turn.reports().len(), 1);
    }

    #[test]
    fn a_store_goes_on_as_it_was_and_one_whose_guard_is_not_there_is_given_another() {
        let phone = Phone::new("guard");
        let made = phone.open().whose();
        let guard = phone.guard();

        let opened_again = phone.open().whose();
        assert!(made.is_some());
        assert_eq!(opened_again, made);
        assert_eq!(phone.guard(), guard);

        // A restored store takes a new name to the server and stays the same on the phone.
        fs::remove_file(phone.place.guard("journal")).unwrap();
        let restored = phone.open().whose();
        assert_eq!(restored, made);
        assert_ne!(phone.guard(), guard);
    }

    // Beside the backed-up store the guard would be restored with it, and a copy would pass for the first.
    #[test]
    fn a_store_lies_where_the_backup_copies_and_its_guard_where_none_does() {
        let phone = Phone::new("folders");
        phone.open().whose();

        let held = ["backed_up", "left_out"].map(|folder| {
            let held = fs::read_dir(phone.root.join(folder)).unwrap();
            let held = held.map(|file| file.unwrap().file_name().into_string().unwrap());
            held.collect::<Vec<_>>()
        });
        assert_eq!(held, [["stores"], ["journal.guard"]]);
    }

    #[test]
    fn a_guard_that_cannot_be_read_is_a_failure_and_one_that_is_no_text_is_replaced() {
        let phone = Phone::new("unread_guard");
        let whose = phone.open().whose();
        let file = phone.place.guard("journal");

        fs::write(&file, [0xff, 0xfe]).unwrap();
        assert_eq!(phone.open().whose(), whose);
        let guard = phone.guard();

        fs::set_permissions(&file, Permissions::from_mode(0o000)).unwrap();

        let told = phone.open().journal_report();
        let cause = Cause::Failure {
            word: "store.guard",
            code: None,
        };
        assert_eq!(told, Report::new(CallName::new("journal.open"), cause));

        fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
        assert_eq!(phone.guard(), guard);
    }

    #[test]
    fn a_call_that_panics_is_told_the_next_one_is_answered_and_a_second_in_a_row_stops_the_store() {
        let phone = Phone::new("panics");
        let device = phone.open();
        let whose = device.whose();

        let (_, turn) = device.run_act(&whose, Act::Panics);
        let [told] = turn.reports() else {
            panic!("one report, and not {turn:?}");
        };
        assert_eq!(told.call(), CallName::new("journal.act"));
        assert!(
            matches!(told.cause(), Cause::Panic(Some(place)) if place.file().ends_with("device.rs"))
        );
        assert_eq!(
            device.run_act(&whose, Act::WritesNothing),
            (Some(()), Turn::default())
        );
        assert_eq!(device.whose(), whose);

        // What stopped it was told by the call that met it.
        assert_eq!(device.run_act(&whose, Act::Panics).1.reports().len(), 1);
        assert_eq!(device.run_act(&whose, Act::Panics).1.reports().len(), 1);
        assert_eq!(
            device.run_act(&whose, Act::WritesNothing),
            (None, Turn::default())
        );
        assert_eq!(phone.open().whose(), whose);
    }

    #[test]
    fn a_file_that_is_no_store_is_told_and_left_as_it_was() {
        let phone = Phone::new("no_store");
        let file = phone.place.made_store("journal").unwrap();
        fs::write(&file, "a page of John Doe's journal, and more of it than a header holds, so that SQLite reads it").unwrap();
        let before = fs::read(&file).unwrap();

        let told = phone.open().journal_report();
        let cause = Cause::Failure {
            word: "store.damaged",
            code: Some(26),
        };
        assert_eq!(told, Report::new(CallName::new("journal.open"), cause));
        assert_eq!(fs::read(&file).unwrap(), before);
    }

    #[test]
    fn a_gym_that_does_not_open_shuts_no_journal_and_opens_once_it_can() {
        let phone = Phone::new("damaged_gym");
        let file = phone.place.made_store("gym").unwrap();
        fs::write(&file, "no store, and more of it than a header holds, so that SQLite reads it, which takes a hundred bytes").unwrap();

        let device = phone.open();
        let cause = Cause::Failure {
            word: "store.damaged",
            code: Some(26),
        };
        let shut = Turn::default().with_report(Report::new(CallName::new("gym.open"), cause));
        assert_eq!(device.gym_picture(), (None, shut));
        assert!(device.journal_room().0.is_some());

        fs::remove_file(&file).unwrap();
        let (program, turn) = device.gym_picture();
        assert!(program.is_some());
        assert_eq!(turn, Turn::default());
    }
}
