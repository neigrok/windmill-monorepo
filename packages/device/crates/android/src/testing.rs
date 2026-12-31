use std::path::PathBuf;
use std::sync::Arc;
use std::{env, fs, process};

use device_coach::changes::Changes;
use device_gym::coach::records::act::{CoachAct, Decision};
use device_gym::errors::ReadError;
use device_gym::gym::Gym;
use device_kit::acts::Outcome;
use device_kit::draft::{Draft, RecordWrite};
use device_kit::store::DataPlace;
use device_roadmap::acts::act::{self, RoadmapAct};
use device_roadmap::acts::list_draft::ListDraft;
use device_roadmap::coach::room::conversation_list::ReadConversations;
use device_roadmap::drawn::RoadmapScope;
use device_roadmap::errors::ActError;
use device_roadmap::roadmaps::Roadmaps;
use product_roadmap::folders::{Folders, SentFolderName};
use product_roadmap::ids::{FolderId, TreeId};
use sync_core::id::{AccountId, RecordId};
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::asked::AskedRequest;
use sync_replica_sqlite::function::{WritePlan, WritingDesk};

use crate::device::{Device, DeviceStartIn};
use crate::roadmap::{AskedRoadmapOut, HeldRoadmap};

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

    // The same for the records of the roadmaps, each draft into the scope that holds them.
    pub fn plant_roadmaps(&self, planted: Vec<(RoadmapScope, Draft)>) {
        let roadmaps = Roadmaps::new(&DataPlace::new(&self.0, &self.0), Presence::new(true));
        let roadmaps = roadmaps.unwrap();

        for (scope, draft) in planted {
            let list = roadmaps.store().read(ReadConversations::new(None)).unwrap();
            let binding = list.into_parts().0.unwrap().binding().cloned();
            let plan = WritePlan::new(binding, ClockReading::new(9000, 1000, "first boot"));

            let planted = roadmaps.act(plan, PlantedRoadmap { scope, draft }).unwrap();
            assert_eq!(planted.outcome(), Outcome::Done(()));
        }
    }

    // A roadmap whose steps go by their ids. Each link leads from the step that is followed.
    pub fn plant_roadmap(&self, id: &str, steps: &[&str], links: &[(&str, &str)]) {
        let tree = Draft::new().with(RecordWrite::create("tree", RecordId::named(id)));
        self.plant_roadmaps(vec![(RoadmapScope::Account, tree)]);
        self.plant_steps(id, steps, links);
    }

    // One that a step of a planted roadmap owns. It knows its place, and the step does not open it yet.
    pub fn plant_owned_roadmap(&self, id: &str, home: &str, step: &str) {
        let place = ObjectBuilder::new().str("tree", home).str("step", step).object();
        let asked = ObjectBuilder::new().str("tree", home).str("root", home);
        let asked = asked.str("step", step).str("subtree", id).object();
        let owned = RecordWrite::create("tree", RecordId::named(id)).with_value("parent", place);

        let made = Draft::new().calling("roadmap.createSubtree", asked).predicting(owned);
        self.plant_roadmaps(vec![(RoadmapScope::Account, made)]);
        self.plant_steps(id, &["small"], &[]);
    }

    fn plant_steps(&self, id: &str, steps: &[&str], links: &[(&str, &str)]) {
        let steps = steps.iter().map(|step| {
            let step_record = RecordWrite::create("node", RecordId::named(step));
            step_record.with_value("label", Json::String((*step).into()))
        });
        let links = links.iter().map(|(from, to)| {
            let ends = [*from, *to].map(|end| Json::String(end.into()));
            RecordWrite::put(
                "edge",
                RecordId::new(&Json::Array(ends.into())).unwrap(),
                true,
            )
        });
        let title = Json::String("Original roadmap".into());
        let named = RecordWrite::new("meta", "meta").with_value("title", title);
        let drawn = steps.chain(links).fold(Draft::new().with(named), Draft::with);
        self.plant_roadmaps(vec![(RoadmapScope::Tree(TreeId::new(id).unwrap()), drawn)]);
    }

    // Two folders under one name, as two phones make them: neither knows of the other's.
    pub fn plant_twins(&self, name: &str) {
        let name = SentFolderName::new(name).unwrap();
        let others = Folders::default();
        let twins = [1, 2].map(|id| others.creation(FolderId::derived(id), &name, None).unwrap());

        let draft = twins.iter().fold(ListDraft::new(), ListDraft::with_folder);
        self.plant_roadmaps(draft.into_written().into_iter().collect());
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn open_roadmap(device: &Device, id: &str) -> Arc<HeldRoadmap> {
    match device.open_roadmap(id.to_owned()).roadmap {
        AskedRoadmapOut::Open { roadmap } => roadmap,
        AskedRoadmapOut::Missing | AskedRoadmapOut::OnItsWay { .. } | AskedRoadmapOut::NotRead => {
            panic!("it is not open")
        }
    }
}

#[derive(Clone)]
struct Planted(Draft);

impl CoachAct for Planted {
    type Made = ();

    const CHANGES: Changes = Changes::Product;

    fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
        Ok(Decision::new((), self.0))
    }
}

#[derive(Clone)]
struct PlantedRoadmap {
    scope: RoadmapScope,
    draft: Draft,
}

impl RoadmapAct for PlantedRoadmap {
    type Made = ();

    fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<act::Decision<()>, ActError> {
        Ok(act::Decision::new((), Some((self.scope, self.draft))))
    }
}
