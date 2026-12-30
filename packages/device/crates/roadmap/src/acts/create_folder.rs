use product_roadmap::folders::{Folders, SentFolderName};
use product_roadmap::ids::{FolderId, TreeId};
use product_roadmap::intent::{RecordWrites, Write};
use product_roadmap::records::Tree;
use product_roadmap::values::GuideText;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::acts::file_roadmap::FileRoadmap;
use crate::acts::list_draft::ListDraft;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;

// A new folder, and with it the roadmap it is made for, where there is one.
#[derive(Clone)]
pub struct CreateFolder {
    name: SentFolderName,
    guide: GuideText,
    roadmap: Option<TreeId>,
}

impl CreateFolder {
    pub fn new(name: SentFolderName, guide: GuideText, roadmap: Option<TreeId>) -> CreateFolder {
        CreateFolder {
            name,
            guide,
            roadmap,
        }
    }

    pub fn decision(
        &self,
        id: FolderId,
        folders: &Folders,
        trees: &[Tree],
    ) -> Result<Decision<FolderId>, Refusal> {
        let created = folders.creation(id, &self.name, Some(&self.guide))?;
        let draft = ListDraft::new().with_folder(&created);

        let mut written = RecordWrites::default();
        written.add(created);
        let after = folders.clone().with_writes(&written);
        after.refuse_over_capacity(folders.alive_count())?;

        let filed = match self.roadmap {
            Some(roadmap) => FileRoadmap::new(roadmap, Some(id)).filing(&after, trees)?,
            None => None,
        };
        let draft = filed.iter().map(Write::record).fold(draft, ListDraft::with_filed);
        Ok(Decision::new(id, draft.into_written()))
    }
}

impl RoadmapAct for CreateFolder {
    type Made = FolderId;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<FolderId>, ActError> {
        let mint = IdMint::new(RoadmapScope::Account, DrawnRecord::FOLDER);
        let id = mint.id(desk, |id| FolderId::new(id).ok())?;

        let mut reading = RoadmapReading::new(desk.store())?;
        let trees = reading.every_tree()?;
        let folders = reading.folders()?;
        Ok(self.decision(id, &folders, &trees)?)
    }
}
