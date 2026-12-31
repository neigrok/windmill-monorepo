use std::collections::BTreeSet;

use device_coach::picture::{PictureBytes, PictureRow};
use product_roadmap::coach::{CoachMessage, CoachThread, CoachWriteFate};
use product_roadmap::ids::{MessageId, ProposalId, ReplicaId, StepId, ThreadId, TreeId};
use product_roadmap::records::Life;
use product_roadmap::time::EpochMillis;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::model::device_row::DeviceRow;
use sync_replica::model::references::RecordName;
use sync_replica::queries::arguments::{ScopeNames, ScopePart, ScopeType};
use sync_replica::queries::device_rows::DeviceRowsPart;
use sync_replica::queries::freshness::Freshness;
use sync_replica::queries::records::RecordsQuery;
use sync_replica::queries::referring::ReferringQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::{View, ViewKind};

use crate::coach::proposals::held_proposal::{ApplyingRow, HeldProposal, HeldProposals};
use crate::coach::records::chat_drafts::{Chat, ChatDrafts};
use crate::coach::records::coach_record::CoachRecord;
use crate::coach::records::conversation::Conversation;
use crate::coach::records::history::History;
use crate::coach::records::picture::MessagePictures;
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

    pub fn proposal(&mut self, id: &ProposalId) -> Result<Option<HeldProposal>, ReadingError> {
        let view = self.named(DrawnRecord::PROPOSAL, id.as_str())?;

        Ok(CoachReading::held(&view)?.pop())
    }

    // Whether the phone draws it at all, in whatever shape.
    pub fn shows_proposal(&mut self, id: &ProposalId) -> Result<bool, ReadingError> {
        let view = self.named(DrawnRecord::PROPOSAL, id.as_str())?;

        Ok(!CoachReading::alive(&view).is_empty())
    }

    // A proposal, with every other about the same roadmap.
    pub fn proposals_beside(&mut self, id: &ProposalId) -> Result<HeldProposals, ReadingError> {
        let held = Vec::from_iter(self.proposal(id)?);

        let about = held.iter().filter_map(|held| held.proposal().tree()).collect();
        self.proposals(held, about)
    }

    pub fn proposals_about(&mut self, tree: TreeId) -> Result<HeldProposals, ReadingError> {
        self.proposals(Vec::new(), BTreeSet::from([tree]))
    }

    // Those a conversation made, with every other about the same roadmaps.
    pub fn proposals_of(&mut self, thread: &ThreadId) -> Result<HeldProposals, ReadingError> {
        let named = RecordId::named(thread.as_str());
        let view = self.referring(DrawnRecord::PROPOSAL, "threadId", named, ViewKind::Drawn)?;
        let held = CoachReading::held(&view)?;

        let about = held.iter().filter_map(|held| held.proposal().tree()).collect();
        self.proposals(held, about)
    }

    // The conversations about a roadmap, without any this build cannot read.
    pub fn threads_about(&mut self, tree: TreeId) -> Result<Vec<ThreadId>, ReadingError> {
        let view = self.about(DrawnRecord::THREAD, tree)?;
        let threads = CoachReading::alive(&view);

        let threads = threads.iter().filter_map(|drawn| CoachRecord::new(drawn).thread().ok());
        Ok(threads.map(|thread| thread.id().clone()).collect())
    }

    // The proposals about it, without any this build cannot read.
    pub fn proposal_ids_about(&mut self, tree: TreeId) -> Result<Vec<ProposalId>, ReadingError> {
        let view = self.about(DrawnRecord::PROPOSAL, tree)?;
        let proposals = CoachReading::alive(&view);

        let held = proposals.iter().filter_map(|drawn| CoachRecord::new(drawn).proposal().ok());
        Ok(held.map(|held| held.id().clone()).collect())
    }

    pub fn history(&mut self, current: Option<TreeId>) -> Result<History, ReadingError> {
        let threads = self.every_thread()?;
        let messages = self.every_message(ViewKind::Drawn)?;
        let proposals = self.every_proposal()?;

        Ok(History::new(threads, &messages, &proposals, current))
    }

    pub fn every_proposal(&mut self) -> Result<HeldProposals, ReadingError> {
        let view = self.every(DrawnRecord::PROPOSAL, ViewKind::Drawn)?;
        let held = CoachReading::held(&view)?;

        self.proposals(held, BTreeSet::new())
    }

    fn proposals(
        &mut self,
        mut held: Vec<HeldProposal>,
        about: BTreeSet<TreeId>,
    ) -> Result<HeldProposals, ReadingError> {
        for tree in about {
            let view = self.about(DrawnRecord::PROPOSAL, tree)?;
            held.extend(CoachReading::held(&view)?);
        }

        let applying = self.rows(ApplyingRow::KIND)?;
        let applying = applying.iter().filter_map(|row| ApplyingRow::proposal(row.row_key()));
        Ok(HeldProposals::new(held, applying.collect()))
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
        let proposals = self.proposals_of(thread)?;
        Ok(Some(Conversation::new(held, messages, fates, &proposals)))
    }

    // The answers that some device is still writing, as far as is known here.
    pub fn running_answers(&mut self) -> Result<Vec<MessageId>, ReadingError> {
        let view = self.every(DrawnRecord::MESSAGE, ViewKind::Drawn)?;
        let messages = CoachReading::alive(&view);

        Ok(messages.iter().filter_map(|drawn| CoachRecord::new(drawn).running_answer()).collect())
    }

    // Whether the server tells of the person's own scope as it changes, and if so what its clock reads at a moment of this phone's.
    pub fn freshness(&mut self, moment: &ClockReading) -> Result<Freshness, ReadingError> {
        let account = RoadmapScope::Account.reference()?;

        Ok(self.reading.store().freshness(&account, moment)?)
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

    // The deleted steps whose words the field of a chat takes over, which is that of the chat about their roadmap alone.
    pub fn left_steps(
        &mut self,
        chat: &Chat,
        drafts: &ChatDrafts,
    ) -> Result<Vec<StepId>, ReadingError> {
        let (Some(tree), None) = (chat.tree(), chat.step()) else {
            return Ok(Vec::new());
        };

        let mut left = Vec::new();
        for step in drafts.steps() {
            if self.reading.step(tree, &step)?.is_deleted() {
                left.push(step);
            }
        }
        Ok(left)
    }

    // Every roadmap, or all of them at once, that something was typed about, by the row that keeps it.
    pub fn every_draft(&mut self) -> Result<Vec<(String, ChatDrafts)>, ReadingError> {
        let rows = self.rows(ChatDrafts::KIND)?;

        let drafts =
            rows.iter().map(|row| (row.row_key().to_owned(), ChatDrafts::new(row.value())));
        Ok(drafts.collect())
    }

    // A picture of this phone's as the person chose it.
    pub fn picture(&mut self, picture: &str) -> Result<Option<PictureBytes>, ReadingError> {
        let row = self.row(&PictureRow::key(picture))?;

        Ok(row.as_ref().and_then(PictureRow::original))
    }

    // Every picture a message or a draft names.
    pub fn named_pictures(
        &mut self,
        drafts: &[(String, ChatDrafts)],
    ) -> Result<BTreeSet<String>, ReadingError> {
        let messages = self.every_message(ViewKind::Stored)?;

        let messages: Vec<&CoachMessage> = messages.iter().collect();

        let mut named = MessagePictures::new(&messages).ids();
        named.extend(drafts.iter().flat_map(|(_, drafts)| drafts.pictures()));
        Ok(named)
    }

    // What every conversation of the person's is about, and every roadmap on their list.
    pub fn spoken_of(&mut self) -> Result<BTreeSet<TreeId>, ReadingError> {
        let threads = self.every_thread()?;

        let trees = self.reading.every_tree()?;
        let listed = trees.iter().filter(|tree| tree.present()).map(|tree| tree.id());
        Ok(threads.iter().filter_map(CoachThread::tree).chain(listed).collect())
    }

    // Whether everything of the person's own scope is here, and no write of the server's is known to be missing.
    pub fn has_caught_up(&mut self) -> Result<bool, ReadingError> {
        let account = RoadmapScope::Account.reference()?;
        Ok(self.reading.store().has_caught_up(&account)?)
    }

    pub fn row(&mut self, key: &str) -> Result<Option<Json>, ReadingError> {
        let rows = self.reading.rows(DeviceRowsPart::Keys(BTreeSet::from([key.into()])))?;

        Ok(rows.first().map(|row| row.value().clone()))
    }

    // The phone's rows of the turns it runs, without any this build cannot read.
    pub fn marks(&mut self) -> Result<Vec<RunningMark>, ReadingError> {
        let rows = self.rows(RunningMark::KIND)?;

        let marks = rows.iter().filter_map(|row| {
            RunningMark::from_row(RunningMark::message_id(row.row_key())?, row.value())
        });
        Ok(marks.collect())
    }

    // Every row of one kind, in the order of their keys.
    pub fn rows(&mut self, kind: &str) -> Result<Vec<DeviceRow>, ReadingError> {
        let mut rows = self.reading.rows(DeviceRowsPart::Kind(kind.into()))?;

        rows.sort_by(|one, other| one.row_key().cmp(other.row_key()));
        Ok(rows)
    }

    fn every_thread(&mut self) -> Result<Vec<CoachThread>, ReadingError> {
        let view = self.every(DrawnRecord::THREAD, ViewKind::Drawn)?;
        let threads = CoachReading::alive(&view);
        let threads = threads.iter().map(|drawn| CoachRecord::new(drawn).thread());

        Ok(threads.collect::<Result<_, Unreadable>>()?)
    }

    fn every_message(&mut self, kind: ViewKind) -> Result<Vec<CoachMessage>, ReadingError> {
        let view = self.every(DrawnRecord::MESSAGE, kind)?;
        let messages = CoachReading::alive(&view);
        let messages = messages.iter().map(|drawn| CoachRecord::new(drawn).message());

        Ok(messages.collect::<Result<_, Unreadable>>()?)
    }

    fn every(&mut self, type_name: &'static str, kind: ViewKind) -> Result<View, ReadingError> {
        let scope = RoadmapScope::Account.reference()?;
        let of_type = ScopeType::new(self.reading.store().registry(), scope, type_name)?;

        Ok(self.reading.store().read(&ViewQuery::new(ScopePart::OneType(of_type), kind))?)
    }

    fn named(&mut self, type_name: &'static str, id: &str) -> Result<View, ReadingError> {
        let names = BTreeSet::from([RecordName::new(type_name, RecordId::named(id))]);
        let names = ScopeNames::new(RoadmapScope::Account.reference()?, names);

        Ok(self.reading.store().read(&ViewQuery::new(ScopePart::Named(names), ViewKind::Drawn))?)
    }

    fn about(&mut self, type_name: &'static str, tree: TreeId) -> Result<View, ReadingError> {
        let named = RecordId::named(&tree.text());

        self.referring(type_name, "treeId", named, ViewKind::Drawn)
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

    fn held(view: &View) -> Result<Vec<HeldProposal>, Unreadable> {
        let proposals = CoachReading::alive(view);

        proposals.iter().map(|drawn| CoachRecord::new(drawn).proposal()).collect()
    }

    fn alive(view: &View) -> Vec<DrawnRecord<'_>> {
        let drawn = RoadmapReading::drawn(view, None).into_iter();

        drawn.filter(|drawn| drawn.record().is_alive()).collect()
    }
}
