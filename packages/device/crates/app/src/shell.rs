use device_account::phone_file::PhoneFile;
use device_account::shell::{Appearance, Room, Shell};
use device_kit::errors::StoreError;
use device_kit::store::DataPlace;
use sync_replica::instance::presence::Presence;

use crate::device::Device;
use crate::door::Opened;
use crate::report::CallName;
use crate::turn::Turn;

impl Opened for PhoneFile {
    const OPENING: CallName = CallName::new("phone.open");
    const SETTING_ASIDE: CallName = CallName::new("phone.set_aside");
    const FILES: &'static str = "phone";

    fn open(place: &DataPlace, _: Presence) -> Result<PhoneFile, StoreError> {
        PhoneFile::new(&place.made_store(PhoneFile::FILES)?)
    }
}

impl Device {
    // What the app remembers of itself. Where that cannot be read it begins as on a new phone.
    pub fn shell(&self) -> (Shell, Turn) {
        let (shell, turn) = self.phone.ask(CallName::new("phone.shell"), PhoneFile::shell);

        (shell.unwrap_or_default(), turn)
    }

    pub fn keep_introduction_seen(&self) -> Turn {
        let call = CallName::new("phone.keep_introduction_seen");
        self.phone.ask(call, PhoneFile::keep_introduction_seen).1
    }

    pub fn keep_appearance(&self, appearance: Appearance) -> Turn {
        let call = CallName::new("phone.keep_appearance");
        self.phone.ask(call, |phone| phone.keep_appearance(appearance)).1
    }

    pub fn keep_last_room(&self, room: Room) -> Turn {
        let call = CallName::new("phone.keep_last_room");
        self.phone.ask(call, |phone| phone.keep_last_room(room)).1
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_account::shell::Opening;

    use super::*;
    use crate::device::DeviceStart;
    use crate::report::{Cause, Report};

    struct Phone(PathBuf);

    impl Phone {
        fn new(test: &str) -> Phone {
            let folder = env::temp_dir().join(format!("shell_{test}_{}", process::id()));
            fs::create_dir_all(&folder).unwrap();
            Phone(folder)
        }

        fn start(&self) -> Device {
            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", tables);
            Device::new(&DataPlace::new(&self.0, &self.0), &start)
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_next_start_opens_where_the_last_one_was_left_and_as_light() {
        let phone = Phone::new("kept");

        let device = phone.start();
        assert_eq!(device.shell(), (Shell::default(), Turn::default()));
        assert_eq!(device.keep_introduction_seen(), Turn::default());
        assert_eq!(phone.start().shell().0.opening(), Opening::WhereToStart);

        assert_eq!(device.keep_last_room(Room::Gym), Turn::default());
        assert_eq!(device.keep_appearance(Appearance::Dark), Turn::default());
        let kept = Shell::new(true, Appearance::Dark, Some(Room::Gym));
        assert_eq!(phone.start().shell(), (kept, Turn::default()));
    }

    #[test]
    fn a_damaged_phone_file_is_told_and_the_app_begins_as_on_a_new_phone_with_every_room_open() {
        let phone = Phone::new("damaged");
        let place = DataPlace::new(&phone.0, &phone.0);
        fs::write(
            place.made_store("phone").unwrap(),
            "Original entity ".repeat(100),
        )
        .unwrap();
        let device = phone.start();

        let cause = Cause::Failure {
            word: "store.damaged",
            code: Some(26),
        };
        let told = Turn::default().with_report(Report::new(PhoneFile::OPENING, cause));
        assert_eq!(device.shell(), (Shell::default(), told));
        assert!(device.journal_room().0.is_some());
        assert!(device.gym_picture().0.is_some());
        let list = device.roadmaps().0.unwrap().into_parts().0;
        assert_eq!(device.first_roadmap(&list).0, None);
    }
}
