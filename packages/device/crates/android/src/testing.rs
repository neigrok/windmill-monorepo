use std::path::PathBuf;
use std::{env, fs, process};

use device_gym::coach::records::act::{CoachAct, Decision};
use device_gym::errors::ReadError;
use device_gym::gym::Gym;
use device_kit::acts::Outcome;
use device_kit::draft::Draft;
use device_kit::store::DataPlace;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::function::{WritePlan, WritingDesk};

use crate::device::{Device, DeviceStartIn};

// A phone's files, of one test's, which go with it.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(test: &str) -> Folder {
        let folder = env::temp_dir().join(format!("android_{test}_{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    pub fn device(&self) -> Device {
        let folder = self.0.to_str().unwrap();

        Device::new(DeviceStartIn {
            backed_up: folder.to_owned(),
            left_out: folder.to_owned(),
            is_present: true,
            boot: "first boot".to_owned(),
            app_version: "1.0.0".to_owned(),
            zone_tables: "/usr/share/zoneinfo".to_owned(),
        })
    }

    // Records of the gym's that no call here makes.
    pub fn plant(&self, draft: Draft) {
        let gym = Gym::new(&DataPlace::new(&self.0, &self.0), Presence::new(true)).unwrap();
        let binding = gym.notes().unwrap().into_parts().0.unwrap().binding().cloned();
        let plan = WritePlan::new(binding, ClockReading::new(9000, 1000, "first boot"));

        let planted = gym.coach_act(plan, Planted(draft)).unwrap();
        assert_eq!(planted.outcome(), Outcome::Done(()));
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Planted(Draft);

impl CoachAct for Planted {
    type Made = ();

    fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
        Ok(Decision::new((), self.0))
    }
}
