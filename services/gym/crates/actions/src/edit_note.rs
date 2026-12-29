use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use product_gym::commands::edit_note::{EditNote, NoteEdit};
use product_gym::note::Note;

// Changes what a note says, in the place it has. Sent again, it finds its words there and writes nothing.
pub struct EditNoteAction(EditNote);

impl EditNoteAction {
    pub fn new(edit: EditNote) -> Self {
        Self(edit)
    }
}

impl WriteAction for EditNoteAction {
    type Answer = NoteEdit;

    const NAME: &'static str = "edit_note";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<NoteEdit>, Undecided> {
        let held = account.find_named(self.0.id().as_str()).await?;
        let mut notes: Vec<Note> = account.find_all().await?;
        notes.sort_by(Note::compare_place);

        let edit = self.0.run(&held, &notes)?;

        let written = match edit.changes_nothing() {
            true => Written::Nothing,
            false => Written::Records(vec![DoorWrite::NoteEdit(edit.clone())]),
        };
        Ok(Decided::new(edit, written))
    }
}
