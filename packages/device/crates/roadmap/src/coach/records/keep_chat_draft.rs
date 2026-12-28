use std::collections::BTreeSet;

use device_coach::asked::ChatDraft;
use device_kit::draft::Draft;
use device_kit::picture_row::PictureRow;
use product_roadmap::records::Life;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::chat_drafts::{Chat, ChatDrafts};
use crate::coach::records::coach_reading::CoachReading;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// Keeps what is typed in a chat until it is sent, on this phone alone. About a roadmap that was deleted nothing is kept.
#[derive(Clone)]
pub struct KeepChatDraft {
    chat: Chat,
    draft: ChatDraft,
    // The picture beside the words, as its row is to keep it, where the phone has none of it yet.
    picture: Option<Json>,
}

impl KeepChatDraft {
    pub fn new(chat: Chat, draft: ChatDraft, picture: Option<Json>) -> KeepChatDraft {
        KeepChatDraft {
            chat,
            draft,
            picture,
        }
    }

    // A picture that leaves the draft goes, unless a message or another chat still names it.
    pub fn decision(
        &self,
        drafts: ChatDrafts,
        is_deleted: bool,
        named_elsewhere: &BTreeSet<String>,
    ) -> Decision<()> {
        let was = drafts.draft(self.chat.step());
        let kept = (!is_deleted && !self.draft.is_empty()).then_some(&self.draft);
        let picture = kept.and_then(ChatDraft::picture).map(PictureRow::key);
        let brought = picture.clone().zip(self.picture.clone());
        if kept == was.as_ref() && brought.is_none() {
            return Decision::new((), None);
        }

        let left = was.as_ref().and_then(ChatDraft::picture).filter(|left| {
            kept.and_then(ChatDraft::picture) != Some(left) && !named_elsewhere.contains(*left)
        });
        let drafts = drafts.with_draft(self.chat.step(), kept);
        let draft = Draft::new().with_device_row(&self.chat.row_key(), drafts.row());
        let draft = match left {
            Some(picture) => draft.with_device_row(&PictureRow::key(picture), None),
            None => draft,
        };
        let draft = match brought {
            Some((key, row)) => draft.with_device_row(&key, Some(row)),
            None => draft,
        };
        Decision::new((), Some((RoadmapScope::Account, draft)))
    }
}

impl RoadmapAct for KeepChatDraft {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let listed = match self.chat.tree() {
            Some(tree) => reading.listed(tree)?,
            None => None,
        };
        let mut reading = CoachReading::new(&mut reading);
        let drafts = reading.drafts(&self.chat)?;

        let was = drafts.draft(self.chat.step());
        let was = was.as_ref().and_then(ChatDraft::picture);
        let named_elsewhere = match was {
            Some(was) if self.draft.picture() != Some(was) => {
                let mut every = reading.every_draft()?;
                every.retain(|(key, _)| *key != self.chat.row_key());
                every.push((
                    self.chat.row_key(),
                    drafts.clone().with_draft(self.chat.step(), None),
                ));
                reading.named_pictures(&every)?
            }
            Some(_) | None => BTreeSet::new(),
        };
        let is_deleted = listed.is_some_and(|tree| !tree.present());
        Ok(self.decision(drafts, is_deleted, &named_elsewhere))
    }
}
