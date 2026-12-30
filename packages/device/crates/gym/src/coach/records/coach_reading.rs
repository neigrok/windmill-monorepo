use std::collections::{BTreeMap, BTreeSet};

use device_coach::asked::ChatRow;
use device_coach::picture::{PictureBytes, PictureRow};
use product_gym::coach::Thread;
use product_gym::ids::{MessageId, ThreadId};
use product_gym::time::EpochMillis;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::model::device_row::DeviceRow;
use sync_replica::model::references::RecordName;
use sync_replica::queries::arguments::{ScopeNames, ScopePart, ScopeType};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica::queries::freshness::Freshness;
use sync_replica::queries::records::RecordsQuery;
use sync_replica::queries::referring::ReferringQuery;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::LentStore;

use crate::coach::records::chat::Chat;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::turn_mark::TurnMark;
use crate::coach::records::turn_message::TurnMessage;
use crate::errors::ReadError;
use crate::records::{GymScope, GymView, StoredRecord};

// What Coach's acts ask of the phone's store in one turn of it.
pub struct CoachReading<'r, 'l, 't> {
    store: &'r mut LentStore<'l, 't>,
    gym: GymScope,
}

impl<'r, 'l, 't> CoachReading<'r, 'l, 't> {
    pub fn new(store: &'r mut LentStore<'l, 't>) -> Result<CoachReading<'r, 'l, 't>, ReadError> {
        Ok(CoachReading {
            store,
            gym: GymScope::new()?,
        })
    }

    // Whether an account holds what is here, so that other devices of its person have it too.
    pub fn is_signed_in(&mut self) -> Result<bool, ReadError> {
        let binding = self.store.read(&BindingQuery)?;

        Ok(binding.is_some_and(|binding| binding.account().is_some()))
    }

    // One that is there, and none that was deleted.
    pub fn thread(&mut self, id: &ThreadId) -> Result<Option<Thread>, ReadError> {
        let drawn = GymView::drawn(self.store)?;

        Ok(drawn.named(GymScope::THREAD, id.as_str(), StoredRecord::thread)?.alive().cloned())
    }

    pub fn message(&mut self, id: &MessageId) -> Result<Option<CoachMessage>, ReadError> {
        let drawn = GymView::drawn(self.store)?;

        Ok(drawn.named(GymScope::MESSAGE, id.as_str(), StoredRecord::message)?.alive().cloned())
    }

    pub fn mark(&mut self) -> Result<TurnMark, ReadError> {
        let turn = self.row(TurnMark::TURN)?;
        let round = self.row(TurnMark::ROUND)?;

        Ok(TurnMark::new(turn.as_ref(), round.as_ref()))
    }

    pub fn turn_message(
        &mut self,
        id: &MessageId,
        replica: &str,
    ) -> Result<TurnMessage, ReadError> {
        let message = self.message(id)?;
        let mark = self.mark()?;

        Ok(TurnMessage::new(
            id.clone(),
            message,
            mark,
            replica.to_owned(),
        ))
    }

    // Those of a conversation as they are drawn, from what the engine keeps of the gym.
    pub fn messages(&mut self, thread: &ThreadId) -> Result<Vec<CoachMessage>, ReadError> {
        let drawn = GymView::drawn(self.store)?;
        let mut said = drawn.records(GymScope::MESSAGE, StoredRecord::said)?;
        said.retain(|said| said.thread() == thread);

        let mut messages = Vec::new();
        for said in &said {
            let id = said.message().as_str();
            let named = drawn.named(GymScope::MESSAGE, id, StoredRecord::message)?;
            messages.extend(named.alive().cloned());
        }
        Ok(messages)
    }

    // The same as they stand beneath a delete that can still be undone, in the order of their ids.
    pub fn stored_messages(&mut self, thread: &ThreadId) -> Result<Vec<CoachMessage>, ReadError> {
        let scope = self.gym.scope().clone();
        let of_type = ScopeType::new(self.store.registry(), scope, GymScope::MESSAGE)?;
        let named = RecordId::named(thread.as_str());
        let view = self.store.read(&ReferringQuery::new(
            of_type,
            "threadId",
            named,
            ViewKind::Stored,
        )?)?;

        let mut messages =
            GymView::new(view.into()).records(GymScope::MESSAGE, StoredRecord::message)?;
        messages.sort_by(|one, other| one.message().id().cmp(other.message().id()));
        Ok(messages)
    }

    // The answers that some device is still writing, as far as is known here.
    pub fn running_answers(&mut self) -> Result<Vec<MessageId>, ReadError> {
        let drawn = GymView::drawn(self.store)?;
        let answers = drawn.records(GymScope::MESSAGE, StoredRecord::running_answer)?;

        Ok(answers.into_iter().flatten().collect())
    }

    // Whether the server tells of the gym as it changes, and if so what its clock reads at a moment of this phone's.
    pub fn freshness(&mut self, moment: &ClockReading) -> Result<Freshness, ReadError> {
        Ok(self.store.freshness(self.gym.scope(), moment)?)
    }

    // The server's time of its last write to a message. None of one it has not taken.
    pub fn written_at(&mut self, message: &MessageId) -> Result<Option<EpochMillis>, ReadError> {
        let name = RecordName::new(GymScope::MESSAGE, RecordId::named(message.as_str()));
        let names = ScopeNames::new(self.gym.scope().clone(), BTreeSet::from([name.clone()]));
        let received = self.store.read(&RecordsQuery::new(ScopePart::Named(names)))?;

        Ok(received.row(&name).map(|row| EpochMillis::new(row.ru().get())))
    }

    pub fn chat_row(&mut self, chat: &Chat) -> Result<ChatRow, ReadError> {
        let row = self.row(&chat.row_key())?;

        Ok(row.as_ref().map(ChatRow::from_row).unwrap_or_default())
    }

    // Everything typed and not sent, by the row that keeps it.
    pub fn chat_rows(&mut self) -> Result<BTreeMap<String, ChatRow>, ReadError> {
        let rows = self.rows(DeviceRowsPart::Kind(Chat::KIND.into()))?;
        let chats =
            rows.iter().map(|row| (row.row_key().to_owned(), ChatRow::from_row(row.value())));

        Ok(chats.filter(|(_, chat)| !chat.is_empty()).collect())
    }

    // A picture as the person chose it. None where this phone does not keep it.
    pub fn picture(&mut self, picture: &str) -> Result<Option<PictureBytes>, ReadError> {
        let row = self.row(&PictureRow::key(picture))?;

        Ok(row.as_ref().and_then(PictureRow::original))
    }

    // Every picture that a message names, or something typed and not sent. The chat that is left out is about to change.
    pub fn named_pictures(&mut self, but: Option<&Chat>) -> Result<BTreeSet<String>, ReadError> {
        let left_out = but.map(Chat::row_key);
        let mut chats = self.chat_rows()?;
        chats.retain(|key, _| Some(key) != left_out.as_ref());
        let typed = chats.values().flat_map(ChatRow::pictures).map(str::to_owned);
        let mut named: BTreeSet<String> = typed.collect();

        let messages = self.gym.read_all(
            self.store,
            ViewKind::Stored,
            GymScope::MESSAGE,
            StoredRecord::message,
        )?;
        let sent = messages.iter().flat_map(CoachMessage::pictures);
        named.extend(sent.map(|picture| picture.id().to_owned()));
        Ok(named)
    }

    // The pictures whose bytes the phone keeps.
    pub fn kept_pictures(&mut self) -> Result<Vec<String>, ReadError> {
        let rows = self.rows(DeviceRowsPart::Kind(PictureRow::KIND.into()))?;
        let kept = rows.iter().filter_map(|row| PictureRow::picture(row.row_key()));

        Ok(kept.map(str::to_owned).collect())
    }

    // Whether everything the person had when they signed in is here.
    pub fn is_whole(&mut self) -> Result<bool, ReadError> {
        self.gym.is_whole(self.store)
    }

    // Whether everything the person has is here, and no write of the server's is known to be missing.
    pub fn has_caught_up(&mut self) -> Result<bool, ReadError> {
        Ok(self.store.has_caught_up(self.gym.scope())?)
    }

    pub fn row(&mut self, key: &str) -> Result<Option<Json>, ReadError> {
        let rows = self.rows(DeviceRowsPart::Keys(BTreeSet::from([key.into()])))?;

        Ok(rows.first().map(|row| row.value().clone()))
    }

    fn rows(&mut self, part: DeviceRowsPart) -> Result<Vec<DeviceRow>, ReadError> {
        let rows = DeviceRowsQuery::new(self.store.registry(), self.gym.scope(), part)?;

        Ok(self.store.read(&rows)?)
    }
}
