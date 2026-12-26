use binding::door::read_account::ReadAccount;
use product_gym::note::Note;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// The notes kept for the Coach, the one that wins first.
pub struct ListNotesAction;

impl ReadAction for ListNotesAction {
    type Answer = Vec<Note>;

    fn closes_stale(&self) -> bool {
        false
    }

    fn reads_whole_log(&self) -> bool {
        false
    }

    async fn read<A: ReadAccount>(&self, account: &mut A) -> Result<Vec<Note>, ReadFailure> {
        let mut notes: Vec<Note> = account.find_all().await?;
        notes.sort_by(Note::compare_place);
        Ok(notes)
    }
}
