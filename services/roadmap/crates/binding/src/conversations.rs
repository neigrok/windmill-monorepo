use std::collections::BTreeSet;
use std::sync::Arc;

use product_roadmap::ids::TreeId;
use sync_core::id::{RecordId, RecordKey};
use sync_server::errors::RuleError;
use sync_server::ports::product::{Change, Locked};

use crate::codec::{RecordCodec, RoadmapLink, RoadmapType};
use crate::held::HeldRows;

// The Coach rows of the conversations an account write ends, each read by the ids that name it, never by its scope.
pub struct EndedConversations {
    codec: Arc<RecordCodec>,
}

impl EndedConversations {
    pub fn new(codec: Arc<RecordCodec>) -> Self {
        Self { codec }
    }

    // The threads and proposals about a lost roadmap, and each ending thread's messages, proposals and write fates.
    pub async fn find_rows<T, L: Locked<T>>(
        &self,
        locked: &mut L,
        joined: &[Change],
        lost: &BTreeSet<TreeId>,
        rows: HeldRows,
    ) -> Result<HeldRows, RuleError> {
        let own = locked.own_scope();
        let account = own.key().clone();
        let of_type = |roadmap_type: RoadmapType| {
            joined.iter().filter(move |change| {
                self.codec.roadmap_type(change.after().record().type_decl()) == roadmap_type
            })
        };
        let died = |change: &&Change| {
            let before = change.before().is_some_and(|row| row.record().is_alive());
            before && !change.after().record().is_alive()
        };

        let lost_ids = self.codec.tree_record_ids(lost);
        let thread_tree = self.codec.ref_field(RoadmapLink::ThreadTree);
        let threads_about = locked.find_by_ref(&own, thread_tree, &lost_ids).await?;
        let proposal_tree = self.codec.ref_field(RoadmapLink::ProposalTree);
        let proposals_about = locked.find_by_ref(&own, proposal_tree, &lost_ids).await?;

        let mut joined_about = Vec::new();
        for change in of_type(RoadmapType::CoachThread) {
            let after = change.after();
            let address = self.codec.address(change.scope(), RoadmapType::CoachThread, after.id());
            let thread = self.codec.thread(&address, after.record())?;
            if thread.tree().is_some_and(|tree| lost.contains(&tree)) {
                joined_about.push(after.id().clone());
            }
        }
        let died_threads = of_type(RoadmapType::CoachThread).filter(died);
        let ending_thread_ids: BTreeSet<RecordId> = died_threads
            .map(|change| change.after().id().clone())
            .chain(joined_about)
            .chain(threads_about.iter().map(|thread| thread.id().clone()))
            .collect();

        let ending_threads: Vec<RecordId> = ending_thread_ids.into_iter().collect();
        let proposal_thread = self.codec.ref_field(RoadmapLink::ProposalThread);
        let thread_proposals = locked.find_by_ref(&own, proposal_thread, &ending_threads).await?;

        let thread_type = self.codec.type_decl(RoadmapType::CoachThread).id();
        let threads: Vec<_> = ending_threads
            .iter()
            .map(|thread| {
                (
                    locked.own_scope(),
                    RecordKey::new(thread_type, thread.clone()),
                )
            })
            .collect();
        let message_type = self.codec.child_type(RoadmapLink::MessageThread);
        let thread_messages = locked.find_children(&threads, message_type).await?;

        let died_messages = of_type(RoadmapType::CoachMessage).filter(died);
        let ending_messages: BTreeSet<RecordId> = died_messages
            .map(|change| change.after().id().clone())
            .chain(thread_messages.values().map(|message| message.id().clone()))
            .collect();
        let messages: Vec<_> = ending_messages
            .into_iter()
            .map(|message| {
                (
                    locked.own_scope(),
                    RecordKey::new(message_type.id(), message),
                )
            })
            .collect();
        let write_fate_type = self.codec.child_type(RoadmapLink::WriteFateMessage);
        let write_fates = locked.find_children(&messages, write_fate_type).await?;

        let rows = rows
            .with_stored(&account, threads_about)
            .with_stored(&account, proposals_about)
            .with_stored(&account, thread_proposals)
            .with_addressed(thread_messages)
            .with_addressed(write_fates);
        Ok(rows)
    }
}
