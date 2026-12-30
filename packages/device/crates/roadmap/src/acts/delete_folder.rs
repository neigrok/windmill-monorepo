use std::collections::BTreeSet;

use product_roadmap::folders::Folders;
use product_roadmap::ids::{FolderId, TreeId};
use product_roadmap::records::{Life, Tree};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::list_draft::ListDraft;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;
use crate::removal::RoadmapRemoval;

// A folder's end, with the roadmaps a person was asked about or with none, which waits on the phone as a roadmap's does.
#[derive(Clone)]
pub struct DeleteFolder {
    folder: FolderId,
    roadmaps: BTreeSet<TreeId>,
}

impl DeleteFolder {
    pub fn new(folder: FolderId, roadmaps: BTreeSet<TreeId>) -> DeleteFolder {
        DeleteFolder { folder, roadmaps }
    }

    // Those asked about that are in it still. One that came since was not asked about, and stays.
    pub fn taken(&self, folders: &Folders, trees: &[Tree]) -> Vec<TreeId> {
        let folder = folders.read_as(self.folder);
        let is_in_it = |tree: &&Tree| {
            let filed = tree.folder().and_then(|filed| folders.read_as(filed));
            filed.is_some() && filed == folder
        };

        let asked = trees.iter().filter(|tree| self.roadmaps.contains(&tree.id()));
        let roots = asked.filter(|tree| tree.present() && tree.parent().is_none());
        roots.filter(is_in_it).map(Tree::id).collect()
    }

    pub fn decision(
        &self,
        folders: &Folders,
        trees: &[Tree],
        removal: &RoadmapRemoval,
    ) -> Decision<()> {
        let ended = folders.ending(self.folder);
        if ended.is_empty() {
            return Decision::new((), None);
        }

        let draft = ended.writes().into_iter().fold(ListDraft::new(), ListDraft::with_folder);
        let taken = self.taken(folders, trees).into_iter();
        let draft = taken.fold(draft, ListDraft::with_deleted).into_draft();
        let draft = removal.written(draft).held();
        Decision::new((), Some((RoadmapScope::Account, draft)))
    }
}

impl RoadmapAct for DeleteFolder {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let trees = reading.every_tree()?;
        let folders = reading.folders()?;
        let removal = RoadmapRemoval::new(&self.taken(&folders, &trees), &trees);
        let removal = removal.read_talks(&mut reading)?.read_rows(&mut reading)?;

        Ok(self.decision(&folders, &trees, &removal))
    }
}
