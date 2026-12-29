use crate::device::Device;
use crate::turn::{Lane, Turn};

// What a phone keeps, each in a file of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreOnPhone {
    Product(Lane),
    // What the app knows of itself, and no work of a person's.
    Phone,
}

// What another try at a store brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tried {
    Opens,
    // Room, time or a newer app may mend it, so nothing but another try is offered.
    Shut,
    // Its file is broken, and no try mends it: a person may have it set aside.
    Damaged,
}

impl Device {
    pub fn try_store(&self, store: StoreOnPhone) -> (Tried, Turn) {
        match store {
            StoreOnPhone::Product(Lane::Roadmap) => self.roadmap.try_again(),
            StoreOnPhone::Product(Lane::Journal) => self.journal.try_again(),
            StoreOnPhone::Product(Lane::Gym) => self.gym.try_again(),
            StoreOnPhone::Phone => self.phone.try_again(),
        }
    }

    // A new store stands in the place of a broken one, whose file stays on the phone. The account's work comes back into it once the change of account went on.
    pub fn set_store_aside(&self, store: StoreOnPhone) -> (Tried, Turn) {
        let (lane, (tried, turn)) = match store {
            StoreOnPhone::Product(Lane::Roadmap) => (Some(Lane::Roadmap), self.roadmap.set_aside()),
            StoreOnPhone::Product(Lane::Journal) => (Some(Lane::Journal), self.journal.set_aside()),
            StoreOnPhone::Product(Lane::Gym) => (Some(Lane::Gym), self.gym.set_aside()),
            StoreOnPhone::Phone => (None, self.phone.set_aside()),
        };

        match (tried, lane) {
            (Tried::Opens, Some(lane)) => (tried, turn.followed_by(Turn::written(lane))),
            (Tried::Opens | Tried::Shut | Tried::Damaged, _) => (tried, turn),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_kit::store::DataPlace;
    use sync_replica::instance::presence::Presence;

    use super::*;
    use crate::device::DeviceStart;
    use crate::report::{CallName, Cause, Report};

    struct Phone {
        root: PathBuf,
        place: DataPlace,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_stores_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();

            let place = DataPlace::new(&root, &root);
            Phone { root, place }
        }

        fn starts(&self) -> Device {
            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", tables);
            Device::new(&self.place, &start)
        }

        fn breaks(&self, files: &str) {
            let file = self.place.made_store(files).unwrap();
            fs::write(file, "Original entity ".repeat(100)).unwrap();
        }

        fn set_aside(&self) -> Vec<String> {
            let Ok(held) = fs::read_dir(self.root.join("set_aside")) else {
                return vec![];
            };
            let names = held.map(|kept| kept.unwrap().file_name().into_string().unwrap());
            let mut names: Vec<String> = names.collect();
            names.sort();
            names
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_broken_store_is_set_aside_whole_each_time_and_told_by_its_product_and_a_code_alone() {
        let phone = Phone::new("broken");
        let gym = StoreOnPhone::Product(Lane::Gym);
        let told = |call: &'static str| {
            let cause = Cause::Failure {
                word: "store.damaged",
                code: Some(26),
            };
            Turn::default().with_report(Report::new(CallName::new(call), cause))
        };

        for before in [vec![], vec!["gym-1"]] {
            phone.breaks("gym");
            fs::write(
                phone.place.store("gym").with_extension("db-shm"),
                "beside it",
            )
            .unwrap();
            fs::write(phone.place.guard("gym"), "the guard of the broken store").unwrap();
            let device = phone.starts();
            assert_eq!(device.try_store(gym), (Tried::Damaged, told("gym.open")));
            assert_eq!(phone.set_aside(), before);

            let turn = told("gym.set_aside").followed_by(Turn::written(Lane::Gym));
            assert_eq!(device.set_store_aside(gym), (Tried::Opens, turn));
            assert!(device.gym_picture().0.is_some());
            let guard = fs::read_to_string(phone.place.guard("gym")).unwrap();
            assert_ne!(guard, "the guard of the broken store");
        }

        assert_eq!(phone.set_aside(), ["gym-1", "gym-2"]);
        let beside = phone.root.join("set_aside/gym-1/gym.db-shm");
        assert_eq!(fs::read_to_string(beside).unwrap(), "beside it");
    }

    // A process that died before the rename left the guard gone and the file as it was.
    #[test]
    fn a_move_that_was_cut_short_is_made_by_the_next_process() {
        let phone = Phone::new("cut_short");
        for files in ["phone", "journal"] {
            phone.breaks(files);
        }
        let _ = fs::remove_file(phone.place.guard("journal"));

        let device = phone.starts();
        for store in [StoreOnPhone::Phone, StoreOnPhone::Product(Lane::Journal)] {
            assert_eq!(device.set_store_aside(store).0, Tried::Opens);
        }
        assert_eq!(phone.set_aside(), ["journal-1", "phone-1"]);
        assert!(device.journal_room().0.is_some());
    }

    #[test]
    fn a_store_that_opens_or_is_shut_for_another_reason_stays_where_it_is() {
        let phone = Phone::new("stays");
        let journal = StoreOnPhone::Product(Lane::Journal);
        assert!(phone.starts().journal_room().0.is_some());

        let whole = phone.starts();
        assert_eq!(whole.try_store(journal), (Tried::Opens, Turn::default()));
        assert_eq!(whole.set_store_aside(journal).0, Tried::Opens);

        let guard = phone.place.guard("journal");
        fs::set_permissions(&guard, Permissions::from_mode(0o000)).unwrap();
        let shut = phone.starts();
        assert_eq!(shut.try_store(journal).0, Tried::Shut);
        assert_eq!(shut.set_store_aside(journal).0, Tried::Shut);
        assert_eq!(phone.set_aside(), [""; 0]);
    }
}
