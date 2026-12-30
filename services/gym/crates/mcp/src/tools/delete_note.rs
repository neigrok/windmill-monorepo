use actions::delete_note::DeleteNoteAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::ids::NoteId;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;

// `delete_note`: a note leaves the page for good.
pub struct DeleteNote {
    note: NoteId,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedNoteOut {
    deleted: bool,
    note_id: String,
}

impl ToolCall for DeleteNote {
    type Out = DeletedNoteOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_list_notes",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let note = arguments.required_id("id", NoteId::new)?;
        Ok(Self { note })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<DeletedNoteOut, Refusal> {
        gym.write(DeleteNoteAction::new(self.note.clone())).await?;

        Ok(DeletedNoteOut {
            deleted: true,
            note_id: self.note.as_str().to_owned(),
        })
    }
}
