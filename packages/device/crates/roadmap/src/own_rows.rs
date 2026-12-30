use device_kit::own_rows::OwnRows;
use product_roadmap::ids::TreeId;
use sync_core::json::Json;
use sync_replica::hooks::answered_push::{KeptRow, RenamedRecord};
use sync_replica::hooks::questions::Hook;

use crate::coach::proposals::replaced_words::ReplacedWords;
use crate::coach::records::chat_drafts::{Chat, ChatDrafts};
use crate::drawn::DrawnRecord;
use crate::landing::LandingNote;
use crate::made_note::MadeNote;
use crate::step::draft::StepDrafts;

// Words typed on a step's page or to Coach, and not saved or sent, are a person's work. Those that an Apply replaced end with their account's stay. Whatever is about a roadmap follows it to the name the service has for it.
pub struct RoadmapRows;

impl RoadmapRows {
    fn is_of(kind: &str, row_key: &str) -> bool {
        row_key.split_once(':').is_some_and(|(of, _)| of == kind)
    }
}

impl OwnRows for RoadmapRows {
    fn kinds(&self, hook: Hook) -> &'static [&'static str] {
        match hook {
            Hook::PendingRows => &[StepDrafts::KIND, ChatDrafts::KIND],
            Hook::EndingRows => &[ReplacedWords::KIND],
            Hook::AdoptedRows | Hook::RenamedRows | Hook::LandedRows => &[
                StepDrafts::KIND,
                ChatDrafts::KIND,
                LandingNote::KIND,
                MadeNote::KIND,
            ],
            Hook::PushResults => &[],
        }
    }

    fn drafts(&self, row_key: &str, row: &Json) -> usize {
        if RoadmapRows::is_of(StepDrafts::KIND, row_key) {
            return StepDrafts::new(row).texts();
        }

        ChatDrafts::new(row).texts()
    }

    fn met(&self, row_key: &str, stood: &Json, came: &Json) -> Json {
        let met = if RoadmapRows::is_of(StepDrafts::KIND, row_key) {
            StepDrafts::new(stood).joined(StepDrafts::new(came)).row()
        } else if RoadmapRows::is_of(ChatDrafts::KIND, row_key) {
            ChatDrafts::new(stood).joined(ChatDrafts::new(came)).row()
        } else if RoadmapRows::is_of(LandingNote::KIND, row_key) {
            Some(LandingNote::new(stood).joined(LandingNote::new(came)).row())
        } else {
            let note = |row| MadeNote::from_row(row_key, row).ok();
            let both = note(stood).zip(note(came));
            both.and_then(|(stood, came)| stood.joined(came).into_row().ok()).flatten()
        };

        met.unwrap_or(stood.clone())
    }

    fn renamed(&self, record: &RenamedRecord, row_key: &str, value: &Json) -> KeptRow {
        let stays = KeptRow::new(Some(row_key), value.clone());
        if record.from().type_name() != DrawnRecord::TREE {
            return stays;
        }
        let id = |id: Option<Box<str>>| id.and_then(|id| TreeId::new(&id).ok());
        let from = id(record.from().id().text());
        let to = id(record.to().id().text());
        let (Some(from), Some(to)) = (from, to) else {
            return stays;
        };

        // The other one was made elsewhere, and what is left to write of this one goes there. A note that cannot be read stays where it is told of.
        if row_key == MadeNote::key(from) {
            let note = MadeNote::from_row(row_key, value).map(|note| note.moved_to(to).into_row());
            return match note {
                Ok(Ok(Some(left))) => KeptRow::new(Some(&MadeNote::key(to)), left),
                Ok(Ok(None)) => KeptRow::new(None, value.clone()),
                Ok(Err(_)) | Err(_) => stays,
            };
        }

        let chats = |tree| Chat::new(Some(tree), None).row_key();
        let moved = if row_key == StepDrafts::key(from) {
            StepDrafts::key(to)
        } else if row_key == LandingNote::key(from) {
            LandingNote::key(to)
        } else if row_key == chats(from) {
            chats(to)
        } else {
            return stays;
        };
        KeptRow::new(Some(&moved), value.clone())
    }
}
