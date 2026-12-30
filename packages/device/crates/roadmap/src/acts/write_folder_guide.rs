use product_roadmap::folders::{Folder, Folders};
use product_roadmap::ids::FolderId;
use product_roadmap::values::GuideText;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::change_folder::ChangeFolder;
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;
use crate::step::draft::Typed;

// What the roadmaps of a folder are for, joined with what was written of it since. An empty one leaves no guide.
#[derive(Clone)]
pub struct WriteFolderGuide {
    folder: FolderId,
    typed: Typed,
}

impl WriteFolderGuide {
    pub fn new(folder: FolderId, typed: Typed) -> WriteFolderGuide {
        WriteFolderGuide { folder, typed }
    }

    pub fn decision(&self, folders: &Folders) -> Result<Decision<()>, Refusal> {
        let now = folders.read_as(self.folder).map_or("", Folder::guide);
        let guide = GuideText::new(&self.typed.joined(now)).map_err(Refusal::Guide)?;

        ChangeFolder::new(self.folder, None, Some(guide)).decision(folders)
    }
}

impl RoadmapAct for WriteFolderGuide {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let folders = RoadmapReading::new(desk.store())?.folders()?;

        Ok(self.decision(&folders)?)
    }
}
