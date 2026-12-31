use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeRef};

use crate::errors::Stopped;
use crate::model::outbox_entry::EntryState;
use crate::model::references::RecordName;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::sender::work::Work;
use crate::store::key::Handle;
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;
use crate::views::view::{Records, ViewPart, ViewSource};

// A tree or an overlay by the record that governs it, whose life says whether the server holds the scope.
#[derive(Clone, Debug)]
pub struct Governed {
    governor: RecordName,
    // The product's scope the record is of.
    scope: ScopeRef,
}

impl Governed {
    // None of a scope that no record governs.
    pub fn new(registry: &Registry, scope: &ScopeRef) -> Option<Self> {
        let (ScopeRef::Tree(tree) | ScopeRef::Overlay(tree)) = scope else {
            return None;
        };

        let governor = registry.type_decl_by_id(registry.governor()?);
        let product = registry.product(governor.scope().product()?);
        let governor = RecordName::new(governor.name(), RecordId::named(tree.as_str()));
        Some(Self {
            governor,
            scope: ScopeRef::Product(product.name().clone()),
        })
    }

    // What is queued for the record.
    pub fn writing(&self, handle: &Handle) -> KeySet {
        KeySet::touching(handle, self.governor.type_name(), self.governor.id())
    }

    // Whether an entry no answer came for yet creates the record: the server holds no such scope before.
    pub(crate) fn awaits_create(
        &self,
        work: &Work<'_>,
        reader: &mut SliceReader<'_>,
    ) -> Result<bool, Stopped> {
        let writing = self.writing(work.meta().handle());
        let writing = Queue::read(reader, work.registry(), &[writing], &Ending::none())?;
        let writing = writing.ok_or(Stopped::Lacking)?;
        let mut unanswered = writing.entries().iter().filter(|entry| match entry.state() {
            EntryState::Held | EntryState::Ready | EntryState::Sent => true,
            EntryState::Acked => false,
        });

        Ok(unanswered.any(|entry| {
            let mut effects = entry.effects().into_iter();
            effects.any(|(_, delta)| *delta.name() == self.governor && delta.creates())
        }))
    }

    // Whether the record is alive as it is drawn or as it is stored.
    pub(crate) fn is_alive(
        &self,
        work: &Work<'_>,
        reader: &mut SliceReader<'_>,
    ) -> Result<bool, Stopped> {
        let registry = work.registry();
        let part = ViewPart::Named(BTreeSet::from([self.governor.clone()]));
        let handle = work.meta().handle();
        let source = ViewSource::read(reader, registry, handle, &self.scope, &part)?;
        let writings: Vec<Selection> =
            part.writings(registry, handle, &self.scope).into_iter().map(Selection::new).collect();
        let queue = Queue::select(reader, registry, &writings, &Ending::none())?;
        let (Some(source), Some(queue)) = (source, queue) else {
            return Err(Stopped::Lacking);
        };

        let records = Records::new(registry, &source, &queue);
        let views = [
            records.drawn(&self.governor),
            records.stored(&self.governor),
        ];
        Ok(views.into_iter().flatten().any(|record| record.is_alive()))
    }
}
