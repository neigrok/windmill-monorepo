use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use binding::receipts::{Receipt, ReceiptKind};
use domain::commands::save_note::{NotePlace, SaveNote};
use domain::note::Note;

// Keeps a note for the Coach, below the ones there are.
pub struct SaveNoteAction(SaveNote);

impl SaveNoteAction {
    pub fn new(save: SaveNote) -> Self {
        Self(save)
    }
}

impl WriteAction for SaveNoteAction {
    type Answer = NotePlace;

    const NAME: &'static str = "save_note";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<NotePlace>, Undecided> {
        let save = &self.0;
        let id = save.id().as_str();
        let receipt = account.find_receipt(ReceiptKind::Note, id).await?;
        let held = account.find_named(id).await?;
        let mut notes: Vec<Note> = account.find_all().await?;
        notes.sort_by(Note::compare_place);

        let first = receipt.as_ref().and_then(|receipt| receipt.first_save(save));
        let order = account.order_after(notes.last().map(Note::order));
        let saved = save.run(first.as_ref(), &held, &notes, &order)?;

        if receipt.is_none() {
            account.add_receipt(Receipt::note(save, saved.place())).await?;
        }
        let written = match saved.created() {
            Some(note) => Written::Records(vec![DoorWrite::Note(note.clone())]),
            None => Written::Nothing,
        };
        Ok(Decided::new(saved.place().clone(), written))
    }
}
