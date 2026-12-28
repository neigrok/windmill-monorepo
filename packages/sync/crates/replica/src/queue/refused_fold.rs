use sync_core::declarations::registry::Registry;

use crate::errors::Stopped;
use crate::model::notice::NoticeContent;
use crate::model::outbox_entry::{EntryPart, EntryState, IntentEvent, OutboxEntry};
use crate::queue::dependents::{Dependents, Fold};
use crate::queue::ending::Ending;
use crate::queue::outbox::Outbox;
use crate::queue::value::Queue;
use crate::store::key::Handle;
use crate::store::slice::SliceReader;

// What hangs on an entry the server refused, by the later entries' places in the order: the part of each queued one that depends on it, and each sent one of which any part does. A sent one passes no dependency on: what hangs on it is held back until its own result comes.
#[derive(Debug)]
pub struct RefusedFold {
    dependents: Dependents,
    parts: Vec<(u64, EntryPart)>,
}

impl RefusedFold {
    // The fold of an entry that left an outbox, over all of the queue that may depend on it. What depends on a dependent is found only once that one is read, so the outbox is joined by what the fold names until nothing new comes.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
        outbox: &mut Outbox,
        refused: &OutboxEntry,
    ) -> Result<Self, Stopped> {
        loop {
            let fold = Self::new(registry, handle, outbox, refused);

            let ranges: Vec<_> = fold.dependents.ranges().into_iter().collect();
            let queue = Queue::read(reader, registry, &ranges, &Ending::none())?;
            if !outbox.join(&queue.ok_or(Stopped::Lacking)?) {
                return Ok(fold);
            }
        }
    }

    // One pass over the entries an outbox holds after the refused one, in their order.
    fn new(registry: &Registry, handle: &Handle, outbox: &Outbox, refused: &OutboxEntry) -> Self {
        let mut dependents = Dependents::new(handle.clone());
        dependents.absorb_entry(registry, refused);

        let mut parts = Vec::new();
        let entries = outbox.entries().into_iter();
        for entry in entries.filter(|entry| entry.commit_order() > refused.commit_order()) {
            let part = dependents.part(registry, entry, Fold::TakenBack);
            if part.is_none() {
                continue;
            }

            match entry.state() {
                EntryState::Held | EntryState::Ready => {
                    dependents.absorb_part(registry, entry, &part);
                }
                EntryState::Sent => {}
                EntryState::Acked => continue,
            }
            parts.push((entry.commit_order(), part));
        }

        Self { dependents, parts }
    }

    // The fold applied: each queued part leaves its entry, which ends where nothing is left of it, and each sent entry becomes an orphan of `origin`. It answers what the origin's notice holds of them, in their order.
    pub fn fold(
        &self,
        registry: &Registry,
        outbox: &mut Outbox,
        origin: &str,
    ) -> Vec<NoticeContent> {
        let mut folded = Vec::new();
        for (order, part) in &self.parts {
            let Some(entry) = outbox.entry(*order).cloned() else {
                continue;
            };

            match entry.state() {
                EntryState::Sent => {
                    folded.push(NoticeContent::orphaned(&entry));
                    outbox.put(entry.with_orphan_of(Some(origin.into())));
                }
                EntryState::Held | EntryState::Ready => {
                    folded.push(NoticeContent::folded(&entry, part));

                    let left = entry.without(part);
                    if left.is_empty(registry) {
                        outbox.put(left.with_orphan_of(Some(origin.into())));
                        outbox.end(*order, IntentEvent::Fold);
                    } else {
                        outbox.put(left);
                    }
                }
                EntryState::Acked => {}
            }
        }

        folded
    }
}
