use product_roadmap::branches::Branches;
use product_roadmap::folders::Folders;
use product_roadmap::ids::{FolderId, TreeId};
use product_roadmap::intent::Write;
use product_roadmap::records::{Life, Tree};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::list_draft::ListDraft;
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;

// Moves a top-level roadmap into a folder, or out of every one.
#[derive(Clone)]
pub struct FileRoadmap {
    tree: TreeId,
    folder: Option<FolderId>,
}

impl FileRoadmap {
    pub fn new(tree: TreeId, folder: Option<FolderId>) -> FileRoadmap {
        FileRoadmap { tree, folder }
    }

    // None where it is there already.
    pub fn filing(
        &self,
        folders: &Folders,
        trees: &[Tree],
    ) -> Result<Option<Write<Tree>>, Refusal> {
        let held = trees.iter().find(|tree| tree.id() == self.tree && tree.present());
        let held = held.ok_or(Refusal::GoneRoadmap(self.tree))?;
        let branches = Branches::new(trees.iter().collect());

        Ok(folders.filing(&branches, held, self.folder)?)
    }

    pub fn decision(&self, folders: &Folders, trees: &[Tree]) -> Result<Decision<()>, Refusal> {
        let filed = self.filing(folders, trees)?;
        let filed = filed.iter().map(Write::record);

        let draft = filed.fold(ListDraft::new(), ListDraft::with_filed);
        Ok(Decision::new((), draft.into_written()))
    }
}

impl RoadmapAct for FileRoadmap {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let trees = reading.every_tree()?;
        let folders = reading.folders()?;

        Ok(self.decision(&folders, &trees)?)
    }
}
