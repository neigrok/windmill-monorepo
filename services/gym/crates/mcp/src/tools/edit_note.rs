use actions::edit_note::EditNoteAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::commands::edit_note::EditNote as EditNoteCommand;
use product_gym::ids::NoteId;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::NoteOut;

// `edit_note`: what a note says, changed in the place it has and answered as it stands.
pub struct EditNote {
    edit: EditNoteCommand,
}

impl ToolCall for EditNote {
    type Out = NoteOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_list_notes",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let id = arguments.required_id("id", NoteId::new)?;
        let title = arguments.optional_string("title", None)?;
        let body = arguments.optional_string("body", None)?;

        Ok(Self {
            edit: EditNoteCommand::new(id, title, body)?,
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<NoteOut, Refusal> {
        let edit = gym.write(EditNoteAction::new(self.edit)).await?;
        Ok(NoteOut::new(edit.note(), edit.position()))
    }
}
