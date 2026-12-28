use device_coach::asked::ChatRow;
use device_kit::own_rows::OwnRows;
use product_gym::ids::WorkoutId;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::hooks::answered_push::{KeptRow, RenamedRecord};
use sync_replica::hooks::questions::Hook;

use crate::coach::records::chat::Chat;
use crate::records::GymScope;
use crate::workout::walk::Walk;

// What a person typed to Coach and did not send is their work. The way they go through a workout follows it to the name the service has for it.
pub struct GymRows;

impl OwnRows for GymRows {
    fn kinds(&self, hook: Hook) -> &'static [&'static str] {
        match hook {
            Hook::PendingRows | Hook::AdoptedRows => &[Chat::KIND],
            Hook::RenamedRows => &[GymScope::WALK],
            Hook::EndingRows | Hook::PushResults | Hook::LandedRows => &[],
        }
    }

    fn drafts(&self, _row_key: &str, row: &Json) -> usize {
        ChatRow::from_row(row).drafts().count()
    }

    fn met(&self, _row_key: &str, stood: &Json, came: &Json) -> Json {
        let met = ChatRow::from_row(stood).joined(ChatRow::from_row(came));

        met.fields().map_or(stood.clone(), ObjectBuilder::object)
    }

    fn renamed(&self, record: &RenamedRecord, row_key: &str, value: &Json) -> KeptRow {
        let id = |id: Option<Box<str>>| id.and_then(|id| WorkoutId::new(&id).ok());
        let from = id(record.from().id().text());
        let to = id(record.to().id().text());

        let is_its_walk = record.from().type_name() == GymScope::WORKOUT
            && from.is_some_and(|from| Walk::key(&from) == row_key);
        match to.filter(|_| is_its_walk) {
            Some(to) => KeptRow::new(Some(&Walk::key(&to)), value.clone()),
            None => KeptRow::new(Some(row_key), value.clone()),
        }
    }
}
