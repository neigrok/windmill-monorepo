use actions::list_notes::ListNotesAction;
use actions::reads::Reads;
use actions::writes::Writes;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::refusals::Refusal;

// `list_notes`: what the person keeps for Coach, the note that wins first.
pub struct ListNotes;

#[derive(Serialize)]
pub struct NotesOut {
    notes: Vec<NoteOut>,
}

#[derive(Serialize)]
pub struct NoteOut {
    position: usize,
    title: String,
    body: String,
}

impl ToolCall for ListNotes {
    type Out = NotesOut;

    const EFFECT: Effect = Effect::Read;

    fn new(_arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        Ok(Self)
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<NotesOut, Refusal> {
        let notes = gym.read(ListNotesAction).await?;

        let notes = notes.iter().enumerate().map(|(position, note)| NoteOut {
            position,
            title: note.title().as_str().to_owned(),
            body: note.body().to_owned(),
        });
        Ok(NotesOut {
            notes: notes.collect(),
        })
    }
}
