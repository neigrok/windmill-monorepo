use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use product_gym::errors::{RecordRef, Refusal};
use product_gym::ids::NoteId;
use product_gym::intent::Named;
use product_gym::note::Note;

// Deletes a note. One that is gone already is done with.
pub struct DeleteNoteAction(NoteId);

impl DeleteNoteAction {
    pub fn new(note: NoteId) -> Self {
        Self(note)
    }
}

impl WriteAction for DeleteNoteAction {
    type Answer = ();

    const NAME: &'static str = "delete_note";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<()>, Undecided> {
        let held: Named<Note> = account.find_named(self.0.as_str()).await?;

        let written = match held {
            Named::Alive(_) => Written::Records(vec![DoorWrite::NoteEnded(self.0.clone())]),
            Named::Dead => Written::Nothing,
            Named::Unknown | Named::Foreign => {
                let named = RecordRef::Note(self.0.clone());
                return Err(Refusal::UnknownRecord(named).into());
            }
        };
        Ok(Decided::new((), written))
    }
}
