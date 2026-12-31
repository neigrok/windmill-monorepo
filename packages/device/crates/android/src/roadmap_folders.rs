use std::sync::Arc;

use device_app::turn::Turn;
use device_roadmap::list::ListedFolder;
use device_roadmap::losses::FolderLosses;
use device_roadmap::step::draft::Typed;
use product_roadmap::folders::Folder;
use product_roadmap::ids::{FolderId, TreeId};

use crate::device::Device;
use crate::roadmap::{HeldRoadmap, HeldRoadmaps, RoadmapAnswerOut, RoadmapLossesOut};
use crate::roadmap_step::TypedWordsIo;
use crate::turn::{FailureOut, TurnOut};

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

    // What its roadmaps are for, which is empty where nobody wrote it. None once the folder is deleted.
    pub fn folder_guide(&self, id: String) -> Result<Option<String>, FailureOut> {
        FailureOut::or_read("roadmap.folder_guide", || {
            let folder = FolderId::new(&id).ok()?;
            let mut listed = self.held().shown().folders().iter();
            let listed = listed.find(|listed| listed.id() == folder);
            listed.map(|listed| listed.guide().to_owned())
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

    // An empty guide is none. What was written elsewhere since it was typed over is joined to it.
    pub fn write_folder_guide(
        &self,
        roadmaps: Arc<HeldRoadmaps>,
        id: String,
        typed: TypedWordsIo,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.write_folder_guide", || {
            let folder = FolderId::new(&id).ok()?;

            Some(self.0.write_folder_guide(roadmaps.held(), folder, Typed::from(typed)))
        })
    }

    // What goes with a folder of `folders`, for the person to be asked about.
    pub fn folder_losses(&self, roadmaps: Arc<HeldRoadmaps>, id: String) -> FolderLossesReadOut {
        let Ok(folder) = FolderId::new(&id) else {
            return FolderLossesReadOut {
                losses: None,
                turn: TurnOut::from(&Turn::default()),
            };
        };
        let (losses, turn) = self.0.folder_losses(roadmaps.held(), folder);

        FolderLossesReadOut {
            losses: losses.as_ref().map(FolderLossesOut::from),
            turn: TurnOut::from(&turn),
        }
    }

    // With those of its roadmaps that the person let go too, of the ones they were asked about. The others are in no folder.
    pub fn delete_folder(
        &self,
        roadmaps: Arc<HeldRoadmaps>,
        id: String,
        taken: Vec<String>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.delete_folder", || {
            let folder = FolderId::new(&id).ok()?;
            let taken = taken.iter().map(|tree| TreeId::new(tree)).collect::<Result<_, _>>();

            Some(self.0.delete_folder(roadmaps.held(), folder, taken.ok()?))
        })
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "FolderLossesRead")]
pub struct FolderLossesReadOut {
    // None where they could not be read.
    pub losses: Option<FolderLossesOut>,
    pub turn: TurnOut,
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "FolderLosses")]
pub struct FolderLossesOut {
    pub has_guide: bool,
    // Those that are listed in it, and what goes with them where they go too.
    pub roadmaps: Vec<String>,
    pub with_roadmaps: RoadmapLossesOut,
}

impl From<&FolderLosses> for FolderLossesOut {
    fn from(losses: &FolderLosses) -> Self {
        FolderLossesOut {
            has_guide: losses.has_guide(),
            roadmaps: losses.roadmaps().iter().map(|tree| tree.text()).collect(),
            with_roadmaps: RoadmapLossesOut::from(losses.with_roadmaps()),
        }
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
            roadmaps: folder.roadmaps().len() as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::roadmap::RoadmapEndOut;
    use crate::testing::Folder;

    #[test]
    fn folders_of_one_name_wait_to_be_settled_and_then_do_not() {
        let folder = Folder::new("twins");
        folder.plant_twins("Work");
        let device = folder.device();
        let roadmaps = || device.roadmaps().roadmaps.unwrap();
        assert!(roadmaps().has_twins_to_settle().unwrap());

        let settled = device.settle_folders(roadmaps());
        assert!(matches!(settled.end, RoadmapEndOut::Done { .. }));
        assert!(!roadmaps().has_twins_to_settle().unwrap());
    }
}
