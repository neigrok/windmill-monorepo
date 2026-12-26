use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use binding::receipts::{Receipt, ReceiptKind};
use product_gym::commands::save_note::{SaveNote, Saved};
use product_gym::errors::{RecordRef, Refusal};
use product_gym::ids::NoteId;
use product_gym::note::Note;

// Keeps a note for the Coach, below the ones there are. Sent again, it answers with the note as it now stands.
pub struct SaveNoteAction(SaveNote);

impl SaveNoteAction {
    pub fn new(save: SaveNote) -> Self {
        Self(save)
    }
}

impl WriteAction for SaveNoteAction {
    type Answer = Saved;

    const NAME: &'static str = "save_note";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<Saved>, Undecided> {
        let save = &self.0;
        let id = save.id().as_str();
        let held = account.find_named(id).await?;
        let mut notes: Vec<Note> = account.find_all().await?;
        notes.sort_by(Note::compare_place);

        let sent = Receipt::note(save);
        if let Some(first) = account.find_receipt(ReceiptKind::Note, id).await? {
            if !first.answers(&sent) {
                return Err(Refusal::IdTaken(RecordRef::Note(save.id().clone())).into());
            }

            let kept = first.came_to(NoteId::new)?;
            return Ok(Decided::new(
                Saved::standing(&notes, &kept)?,
                Written::Nothing,
            ));
        }

        let order = account.order_after(notes.last().map(Note::order));
        let saved = save.run(&held, &notes, &order)?;

        account.add_receipt(sent.with_result(saved.note().id().as_str())).await?;
        let written = match saved.is_new() {
            true => Written::Records(vec![DoorWrite::Note(saved.note().clone())]),
            false => Written::Nothing,
        };
        Ok(Decided::new(saved, written))
    }
}
