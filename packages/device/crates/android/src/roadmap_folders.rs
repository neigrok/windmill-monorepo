use std::sync::Arc;

use device_roadmap::list::ListedFolder;
use product_roadmap::folders::Folder;
use product_roadmap::ids::{FolderId, TreeId};

use crate::device::Device;
use crate::roadmap::{HeldRoadmap, HeldRoadmaps, RoadmapAnswerOut};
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

    // Whether folders of one name wait for `settle_folders`.
    pub fn has_twins_to_settle(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("roadmap.has_twins_to_settle", || {
            self.held().shown().has_twins_to_settle()
        })
    }
}

#[uniffi::export]
impl Device {
    // With the roadmap that it is made for, where there is one.
    pub fn create_folder(
        &self,
        roadmaps: Arc<HeldRoadmaps>,
        name: String,
        roadmap: Option<String>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.create_folder", || {
            let tree = roadmap.map(|roadmap| TreeId::new(&roadmap)).transpose().ok()?;

            Some(self.0.create_folder(roadmaps.held(), &name, tree))
        })
    }

    // Into one of `folders`, or out of every one.
    pub fn file_roadmap(
        &self,
        roadmaps: Arc<HeldRoadmaps>,
        id: String,
        folder: Option<String>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.file", || {
            let tree = TreeId::new(&id).ok()?;
            let folder = folder.map(|folder| FolderId::new(&folder)).transpose().ok()?;

            Some(self.0.file_roadmap(roadmaps.held(), tree, folder))
        })
    }

    // The same for the one that is open.
    pub fn file_open_roadmap(
        &self,
        roadmap: Arc<HeldRoadmap>,
        folder: Option<String>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.file", || {
            let tree = roadmap.held().shown().tree();
            let folder = folder.map(|folder| FolderId::new(&folder)).transpose().ok()?;

            Some(self.0.file_roadmap(roadmap.held(), tree, folder))
        })
    }

    // Folders of one name become one. Nothing is written where there are none.
    pub fn settle_folders(&self, roadmaps: Arc<HeldRoadmaps>) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.settle_folders", || {
            Some(self.0.settle_folders(roadmaps.held()))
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

// A folder that a roadmap can be moved to.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapFolder")]
pub struct RoadmapFolderOut {
    pub id: String,
    pub name: String,
}

impl From<&Folder> for RoadmapFolderOut {
    fn from(folder: &Folder) -> Self {
        RoadmapFolderOut {
            id: folder.id().text(),
            name: folder.name().text().to_owned(),
        }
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

#[cfg(test)]
mod tests {
    use crate::testing::Folder;

    #[test]
    fn folders_of_one_name_wait_to_be_settled_and_then_do_not() {
        let folder = Folder::new("twins");
        folder.plant_twins("Work");
        let device = folder.device();
        let roadmaps = || device.roadmaps().roadmaps.unwrap();
        assert!(roadmaps().has_twins_to_settle().unwrap());

        device.settle_folders(roadmaps());
        assert!(!roadmaps().has_twins_to_settle().unwrap());
    }
}
