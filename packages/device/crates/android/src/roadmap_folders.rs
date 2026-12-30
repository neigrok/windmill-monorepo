use std::sync::Arc;

use device_roadmap::list::ListedFolder;
use product_roadmap::ids::FolderId;

use crate::device::Device;
use crate::roadmap::{HeldRoadmaps, RoadmapAnswerOut};
use crate::turn::FailureOut;

#[uniffi::export]
impl HeldRoadmaps {
    // By name.
    pub fn folders(&self) -> Result<Vec<ListedFolderOut>, FailureOut> {
        FailureOut::or_read("roadmap.folders", || {
            self.held().shown().folders().iter().map(ListedFolderOut::from).collect()
        })
    }

    // The one that a folder seen earlier is read as now, by its id and by the name it had. None once it is deleted.
    pub fn standing_folder(
        &self,
        id: String,
        seen_name: String,
    ) -> Result<Option<ListedFolderOut>, FailureOut> {
        FailureOut::or_read("roadmap.standing_folder", || {
            let seen = FolderId::new(&id).ok()?;
            self.held().shown().standing_folder(seen, &seen_name).map(ListedFolderOut::from)
        })
    }
}

#[uniffi::export]
impl Device {
    pub fn create_folder(&self, roadmaps: Arc<HeldRoadmaps>, name: String) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.create_folder", || {
            Some(self.0.create_folder(roadmaps.held(), &name, None))
        })
    }

    pub fn rename_folder(
        &self,
        roadmaps: Arc<HeldRoadmaps>,
        id: String,
        name: String,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.rename_folder", || {
            let folder = FolderId::new(&id).ok()?;

            Some(self.0.rename_folder(roadmaps.held(), folder, &name))
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ListedFolder")]
pub struct ListedFolderOut {
    pub id: String,
    pub name: String,
    // How many of the listed roadmaps are in it.
    pub roadmaps: u32,
}

impl From<&ListedFolder> for ListedFolderOut {
    fn from(folder: &ListedFolder) -> Self {
        ListedFolderOut {
            id: folder.id().text(),
            name: folder.name().to_owned(),
            roadmaps: folder.roadmaps() as u32,
        }
    }
}
