use actions::reads::Reads;
use actions::save_note::SaveNoteAction;
use actions::writes::Writes;
use product_gym::commands::save_note::SaveNote as SaveNoteCommand;
use product_gym::ids::NoteId;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::NoteOut;

// `save_note`: something the person said, kept for Coach below the notes there are.
pub struct SaveNote {
    save: SaveNoteCommand,
}

#[derive(Serialize)]
pub struct SavedNoteOut {
    saved: bool,
    note: NoteOut,
}

impl ToolCall for SaveNote {
    type Out = SavedNoteOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_list_notes",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let id = arguments.required_id("id", NoteId::new)?;
        let title = arguments.required_string("title", None)?;
        let body = arguments.required_string("body", None)?;

        Ok(Self {
            save: SaveNoteCommand::new(id, title, body)?,
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<SavedNoteOut, Refusal> {
        let saved = gym.write(SaveNoteAction::new(self.save)).await?;

        Ok(SavedNoteOut {
            saved: true,
            note: NoteOut::new(saved.note(), saved.position()),
        })
    }
}
