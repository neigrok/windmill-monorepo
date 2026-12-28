use std::collections::BTreeSet;

use product_roadmap::coach::{CoachMessage, CoachThread, CoachWriteFate};
use product_roadmap::ids::{MessageId, ProposalId, ReplicaId, ThreadId, TreeId};
use product_roadmap::records::Life;
use product_roadmap::time::EpochMillis;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica::model::device_row::DeviceRow;
use sync_replica::model::references::RecordName;
use sync_replica::queries::arguments::{ScopeNames, ScopePart, ScopeType};
use sync_replica::queries::device_rows::DeviceRowsPart;
use sync_replica::queries::records::RecordsQuery;
use sync_replica::queries::referring::ReferringQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::{View, ViewKind};

use crate::coach::records::chat_drafts::{Chat, ChatDrafts};
use crate::coach::records::coach_record::CoachRecord;
use crate::coach::records::conversation::Conversation;
use crate::coach::records::picture::CoachPicture;
use crate::coach::records::running_mark::RunningMark;
use crate::coach::records::turn_message::TurnMessage;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ReadingError, Unreadable};
use crate::reading::RoadmapReading;

// What Coach's acts ask of a person's own records, in the one turn of the store that a reading of roadmaps is.
pub struct CoachReading<'r, 's, 'l, 't> {
    reading: &'r mut RoadmapReading<'s, 'l, 't>,
}

impl<'r, 's, 'l, 't> CoachReading<'r, 's, 'l, 't> {
    pub fn new(reading: &'r mut RoadmapReading<'s, 'l, 't>) -> CoachReading<'r, 's, 'l, 't> {
        CoachReading { reading }
    }

    // One that is there, and none that was deleted.
    pub fn thread(&mut self, id: &ThreadId) -> Result<Option<CoachThread>, ReadingError> {
        let view = self.named(DrawnRecord::THREAD, id.as_str())?;
        let threads = CoachReading::alive(&view);

        let thread = threads.first().map(|drawn| CoachRecord::new(drawn).thread());
        Ok(thread.transpose()?)
    }

    pub fn message(&mut self, id: &MessageId) -> Result<Option<CoachMessage>, ReadingError> {
        let view = self.named(DrawnRecord::MESSAGE, id.as_str())?;
        let messages = CoachReading::alive(&view);

        let message = messages.first().map(|drawn| CoachRecord::new(drawn).message());
        Ok(message.transpose()?)
    }

    pub fn turn_message(
        &mut self,
        id: &MessageId,
        replica: ReplicaId,
    ) -> Result<TurnMessage, ReadingError> {
        let message = self.message(id)?;
        let row = self.row(&RunningMark::key(id))?;

        Ok(TurnMessage::new(id.clone(), message, row, replica))
    }

    // Those of a conversation as they are drawn, or as they stand beneath a delete that can still be undone.
    pub fn messages(
        &mut self,
        thread: &ThreadId,
        kind: ViewKind,
    ) -> Result<Vec<CoachMessage>, ReadingError> {
        let named = RecordId::named(thread.as_str());
        let view = self.referring(DrawnRecord::MESSAGE, "threadId", named, kind)?;
        let messages = CoachReading::alive(&view);

        let messages = messages.iter().map(|drawn| CoachRecord::new(drawn).message());
        Ok(messages.collect::<Result<Vec<CoachMessage>, Unreadable>>()?)
    }

    pub fn write_fates(
        &mut self,
        message: &MessageId,
    ) -> Result<Vec<CoachWriteFate>, ReadingError> {
        let named = RecordId::named(message.as_str());
        let view = self.referring(DrawnRecord::WRITE_FATE, "messageId", named, ViewKind::Drawn)?;
        let fates = CoachReading::alive(&view);

        let fates = fates.iter().map(|drawn| CoachRecord::new(drawn).write_fate());
        Ok(fates.collect::<Result<Vec<CoachWriteFate>, Unreadable>>()?)
    }

    // In the order of their ids.
    pub fn proposal_ids(&mut self, thread: &ThreadId) -> Result<Vec<ProposalId>, ReadingError> {
        let named = RecordId::named(thread.as_str());
        let view = self.referring(DrawnRecord::PROPOSAL, "threadId", named, ViewKind::Drawn)?;
        let proposals = CoachReading::alive(&view);

        let ids = proposals.iter().map(|drawn| CoachRecord::new(drawn).proposal_id());
        let mut ids = ids.collect::<Result<Vec<ProposalId>, Unreadable>>()?;
        ids.sort();
        Ok(ids)
    }

    pub fn conversation(
        &mut self,
        thread: &ThreadId,
    ) -> Result<Option<Conversation>, ReadingError> {
        let Some(held) = self.thread(thread)? else {
            return Ok(None);
        };

        let messages = self.messages(thread, ViewKind::Drawn)?;
        let mut fates = Vec::new();
        for message in &messages {
            fates.extend(self.write_fates(message.id())?);
        }
        Ok(Some(Conversation::new(held, messages, fates)))
    }

    // The server's time of its last write to a message. None of one it has not taken.
    pub fn written_at(&mut self, message: &MessageId) -> Result<Option<EpochMillis>, ReadingError> {
        let name = RecordName::new(DrawnRecord::MESSAGE, RecordId::named(message.as_str()));
        let names = BTreeSet::from([name.clone()]);
        let names = ScopeNames::new(RoadmapScope::Account.reference()?, names);
        let received = self.reading.store().read(&RecordsQuery::new(ScopePart::Named(names)))?;

        Ok(received.row(&name).map(|row| EpochMillis::new(row.ru().get())))
    }

    pub fn drafts(&mut self, chat: &Chat) -> Result<ChatDrafts, ReadingError> {
        let row = self.row(&chat.row_key())?;

        Ok(row.as_ref().map(ChatDrafts::new).unwrap_or_default())
    }

    // Every roadmap, or all of them at once, that something was typed about, by the row that keeps it.
    pub fn every_draft(&mut self) -> Result<Vec<(String, ChatDrafts)>, ReadingError> {
        let rows = self.rows(ChatDrafts::KIND)?;

        let drafts =
            rows.iter().map(|row| (row.row_key().to_owned(), ChatDrafts::new(row.value())));
        Ok(drafts.collect())
    }

    // Every picture a message or a draft names.
    pub fn named_pictures(
        &mut self,
        drafts: &[(String, ChatDrafts)],
    ) -> Result<BTreeSet<String>, ReadingError> {
        let scope = RoadmapScope::Account.reference()?;
        let of_type = ScopeType::new(self.reading.store().registry(), scope, DrawnRecord::MESSAGE)?;
        let every = ViewQuery::new(ScopePart::OneType(of_type), ViewKind::Stored);
        let view = self.reading.store().read(&every)?;
        let messages = CoachReading::alive(&view);
        let messages = messages.iter().map(|drawn| CoachRecord::new(drawn).message());
        let messages = messages.collect::<Result<Vec<CoachMessage>, Unreadable>>()?;

        Ok(CoachPicture::every_named(&messages, drafts))
    }

    // What every conversation of the person's is about, and every roadmap on their list.
    pub fn spoken_of(&mut self) -> Result<BTreeSet<TreeId>, ReadingError> {
        let scope = RoadmapScope::Account.reference()?;
        let of_type = ScopeType::new(self.reading.store().registry(), scope, DrawnRecord::THREAD)?;
        let every = ViewQuery::new(ScopePart::OneType(of_type), ViewKind::Drawn);
        let view = self.reading.store().read(&every)?;
        let threads = CoachReading::alive(&view);
        let threads = threads.iter().map(|drawn| CoachRecord::new(drawn).thread());
        let threads = threads.collect::<Result<Vec<CoachThread>, Unreadable>>()?;

        let trees = self.reading.every_tree()?;
        let listed = trees.iter().filter(|tree| tree.present()).map(|tree| tree.id());
        Ok(threads.iter().filter_map(CoachThread::tree).chain(listed).collect())
    }

    // Whether everything the person has is here. Nothing pulls yet, so it is where nobody signed in.
    pub fn has_caught_up(&self) -> bool {
        !self.reading.is_signed_in()
    }

    pub fn row(&mut self, key: &str) -> Result<Option<Json>, ReadingError> {
        let rows = self.reading.rows(DeviceRowsPart::Keys(BTreeSet::from([key.into()])))?;

        Ok(rows.first().map(|row| row.value().clone()))
    }

    // Every row of one kind, in the order of their keys.
    pub fn rows(&mut self, kind: &str) -> Result<Vec<DeviceRow>, ReadingError> {
        let mut rows = self.reading.rows(DeviceRowsPart::Kind(kind.into()))?;

        rows.sort_by(|one, other| one.row_key().cmp(other.row_key()));
        Ok(rows)
    }

    fn named(&mut self, type_name: &'static str, id: &str) -> Result<View, ReadingError> {
        let names = BTreeSet::from([RecordName::new(type_name, RecordId::named(id))]);
        let names = ScopeNames::new(RoadmapScope::Account.reference()?, names);

        Ok(self.reading.store().read(&ViewQuery::new(ScopePart::Named(names), ViewKind::Drawn))?)
    }

    fn referring(
        &mut self,
        type_name: &'static str,
        via: &str,
        target: RecordId,
        kind: ViewKind,
    ) -> Result<View, ReadingError> {
        let scope = RoadmapScope::Account.reference()?;
        let of_type = ScopeType::new(self.reading.store().registry(), scope, type_name)?;

        Ok(self.reading.store().read(&ReferringQuery::new(of_type, via, target, kind)?)?)
    }

    fn alive(view: &View) -> Vec<DrawnRecord<'_>> {
        let drawn = RoadmapReading::drawn(view, None).into_iter();

        drawn.filter(|drawn| drawn.record().is_alive()).collect()
    }
}
