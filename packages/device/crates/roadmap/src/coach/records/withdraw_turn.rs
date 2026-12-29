use device_coach::asked::ChatDraft;
use device_kit::draft::{Draft, RecordWrite};
use device_kit::picture_row::PictureRow;
use product_roadmap::coach::CoachMessage;
use sync_core::id::RecordId;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::chat_drafts::{Chat, ChatDrafts};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::open_turn::TurnIds;
use crate::coach::records::picture::MessagePictures;
use crate::coach::records::running_mark::RunningMark;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// A conversation as a withdrawal finds it: whether it is drawn, what it holds beneath any held delete, and whether the turn still runs here.
pub struct WithdrawnFrom {
    is_drawn: bool,
    messages: Vec<CoachMessage>,
    is_marked: bool,
}

impl WithdrawnFrom {
    pub fn new(is_drawn: bool, messages: Vec<CoachMessage>, is_marked: bool) -> WithdrawnFrom {
        WithdrawnFrom {
            is_drawn,
            messages,
            is_marked,
        }
    }
}

// A turn of which nothing was taken never happened. Its two messages go, its conversation where it held nothing else, and the question stands in its chat's draft again, all at once.
#[derive(Clone)]
pub struct WithdrawTurn {
    ids: TurnIds,
    chat: Chat,
    asked: ChatDraft,
}

impl WithdrawTurn {
    pub fn new(ids: TurnIds, chat: Chat, asked: ChatDraft) -> WithdrawTurn {
        WithdrawTurn { ids, chat, asked }
    }

    // What goes. The rows of its pictures go too, but for one that is named still.
    pub fn removal(&self, from: &WithdrawnFrom, named: Option<&str>) -> Draft {
        let is_of_turn = |message: &&CoachMessage| {
            message.id() == self.ids.person() || message.id() == self.ids.coach()
        };
        let withdrawn: Vec<&CoachMessage> = from.messages.iter().filter(is_of_turn).collect();
        if withdrawn.is_empty() && !from.is_marked {
            return Draft::new();
        }

        let delete = |type_name, id: &str| RecordWrite::delete(type_name, RecordId::named(id));
        let mut draft = withdrawn.iter().fold(Draft::new(), |draft, message| {
            draft.with(delete(DrawnRecord::MESSAGE, message.id().as_str()))
        });
        if from.is_drawn && withdrawn.len() == from.messages.len() {
            draft = draft.with(delete(DrawnRecord::THREAD, self.ids.thread().as_str()));
        }
        let draft = match withdrawn.is_empty() {
            true => draft,
            false => draft.held(),
        };

        let named = named.map(PictureRow::key);
        let mut pictures = MessagePictures::new(&withdrawn).kept_rows();
        pictures.retain(|key| Some(key) != named.as_ref());
        let draft = pictures.iter().fold(draft, |draft, key| draft.with_device_row(key, None));
        match from.is_marked {
            true => draft.with_device_row(&RunningMark::key(self.ids.coach()), None),
            false => draft,
        }
    }

    // A turn this phone marks no more was withdrawn already, and gives nothing back twice. The picture stays with the words.
    pub fn decision(&self, from: &WithdrawnFrom, drafts: ChatDrafts) -> Decision<()> {
        if !from.is_marked {
            return Decision::new((), None);
        }

        let asked = self.asked.clone();
        let asked = match drafts.draft(self.chat.step()) {
            Some(typed_since) => asked.followed_by(typed_since),
            None => asked,
        };
        let drafts = drafts.with_draft(self.chat.step(), Some(&asked));
        let draft =
            self.removal(from, asked.picture()).with_device_row(&self.chat.row_key(), drafts.row());
        Decision::new((), Some((RoadmapScope::Account, draft)))
    }
}

impl RoadmapAct for WithdrawTurn {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let mut reading = CoachReading::new(&mut reading);
        let is_drawn = reading.thread(self.ids.thread())?.is_some();
        let messages = reading.messages(self.ids.thread(), ViewKind::Stored)?;
        let mark = reading.row(&RunningMark::key(self.ids.coach()))?;
        let drafts = reading.drafts(&self.chat)?;

        let from = WithdrawnFrom::new(is_drawn, messages, mark.is_some());
        Ok(self.decision(&from, drafts))
    }
}
