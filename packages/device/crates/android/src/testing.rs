use std::path::PathBuf;
use std::{env, fs, process};

use device_gym::coach::records::act::{Changes, CoachAct, Decision};
use device_gym::errors::ReadError;
use device_gym::gym::Gym;
use device_kit::acts::Outcome;
use device_kit::draft::Draft;
use device_kit::store::DataPlace;
use device_roadmap::acts::act::{Decision as RoadmapDecision, RoadmapAct};
use device_roadmap::acts::list_draft::ListDraft;
use device_roadmap::errors::ActError;
use device_roadmap::roadmaps::Roadmaps;
use product_roadmap::folders::{Folders, SentFolderName};
use product_roadmap::ids::FolderId;
use sync_core::id::AccountId;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::asked::AskedRequest;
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

    fn gym(&self) -> Gym {
        Gym::new(&DataPlace::new(&self.0, &self.0), Presence::new(true)).unwrap()
    }

    // The gym's store alone, to which nothing of the account's has come yet.
    pub fn sign_in(&self) {
        let sign_in = || AskedRequest::SignIn {
            account: AccountId::new("John Doe").unwrap(),
            holds_records: Default::default(),
            answers: Default::default(),
            asks: false,
        };

        self.gym().store().change_account(sign_in).unwrap();
    }

    // Records of the gym's that no call here makes.
    pub fn plant(&self, draft: Draft) {
        let gym = self.gym();
        let binding = gym.notes().unwrap().into_parts().0.unwrap().binding().cloned();
        let plan = WritePlan::new(binding, ClockReading::new(9000, 1000, "first boot"));

        let planted = gym.coach_act(plan, Planted(draft)).unwrap();
        assert_eq!(planted.outcome(), Outcome::Done(()));
    }

    // Two folders under one name, as two phones make them.
    pub fn plant_twins(&self, name: &str) {
        let place = DataPlace::new(&self.0, &self.0);
        let roadmaps = Roadmaps::new(&place, Presence::new(true)).unwrap();
        let list = roadmaps.list("1.0.0").unwrap().into_parts().0.unwrap();
        let clock = ClockReading::new(9000, 1000, "first boot");
        let plan = WritePlan::new(list.binding().cloned(), clock);

        let twins = PlantedTwins(SentFolderName::new(name).unwrap());
        let planted = roadmaps.act(plan, twins).unwrap();
        assert_eq!(planted.outcome(), Outcome::Done(()));
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone)]
struct Planted(Draft);

impl CoachAct for Planted {
    type Made = ();

    const CHANGES: Changes = Changes::Gym;

    fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
        Ok(Decision::new((), self.0))
    }
}

#[derive(Clone)]
struct PlantedTwins(SentFolderName);

impl RoadmapAct for PlantedTwins {
    type Made = ();

    // Neither phone knows of the other's.
    fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<RoadmapDecision<()>, ActError> {
        let others = Folders::default();
        let twins = [1, 2].map(|id| others.creation(FolderId::derived(id), &self.0, None).unwrap());

        let draft = twins.iter().fold(ListDraft::new(), ListDraft::with_folder);
        Ok(RoadmapDecision::new((), draft.into_written()))
    }
}
