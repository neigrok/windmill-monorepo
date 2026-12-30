use product_roadmap::folders::Folders;
use product_roadmap::intent::Write;
use product_roadmap::records::Tree;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::list_draft::ListDraft;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// Folders that two phones made under one name are read as one, and become one: first what is in the younger ones goes to the eldest, and asked again they end, which waits as any folder's end does. It makes known whether any is left to end.
#[derive(Clone)]
pub struct SettleFolders;

impl SettleFolders {
    pub fn decision(&self, folders: &Folders, trees: &[Tree]) -> Decision<bool> {
        let ending = folders.twins_ending();
        let settling = folders.settling(trees);
        if settling.is_empty() {
            let draft = ending.writes().into_iter().fold(ListDraft::new(), ListDraft::with_folder);
            let written = draft.into_written();
            return Decision::new(false, written.map(|(scope, draft)| (scope, draft.held())));
        }

        let filed = settling.trees().writes().into_iter().map(Write::record);
        let draft = filed.fold(ListDraft::new(), ListDraft::with_filed);
        let guided = settling.folders().writes().into_iter();
        let draft = guided.fold(draft, ListDraft::with_folder);
        Decision::new(!ending.is_empty(), draft.into_written())
    }
}

impl RoadmapAct for SettleFolders {
    type Made = bool;

    // A roadmap that is still on its way may be in a younger one, so nothing is settled before all of the list is here.
    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<bool>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        if !reading.is_whole(RoadmapScope::Account)? {
            return Ok(Decision::new(false, None));
        }

        let trees = reading.every_tree()?;
        let folders = reading.folders()?;
        Ok(self.decision(&folders, &trees))
    }
}
