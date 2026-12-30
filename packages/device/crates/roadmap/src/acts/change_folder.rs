use product_roadmap::folders::{Folders, SentFolderName};
use product_roadmap::ids::FolderId;
use product_roadmap::values::GuideText;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::list_draft::ListDraft;
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;

// What a folder is called, or its guide. What is none stays as it is.
#[derive(Clone)]
pub struct ChangeFolder {
    folder: FolderId,
    name: Option<SentFolderName>,
    guide: Option<GuideText>,
}

impl ChangeFolder {
    pub fn new(
        folder: FolderId,
        name: Option<SentFolderName>,
        guide: Option<GuideText>,
    ) -> ChangeFolder {
        ChangeFolder {
            folder,
            name,
            guide,
        }
    }

    pub fn decision(&self, folders: &Folders) -> Result<Decision<()>, Refusal> {
        let written = folders.change(self.folder, self.name.as_ref(), self.guide.as_ref())?;

        let draft = written.writes().into_iter().fold(ListDraft::new(), ListDraft::with_folder);
        Ok(Decision::new((), draft.into_written()))
    }
}

impl RoadmapAct for ChangeFolder {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let folders = RoadmapReading::new(desk.store())?.folders()?;

        Ok(self.decision(&folders)?)
    }
}
