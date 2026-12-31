use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{ProductName, RecordId, ScopeRef};

use crate::errors::BodyError;
use crate::model::cursor_rec::CursorRec;
use crate::model::references::RecordName;
use crate::model::scope_records::KnownScope;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::key::{Handle, KeyPart, Range, Table};
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Found, SliceReader};
use crate::views::view::{Records, ViewPart, ViewSource};

// The record that governs a tree, which lives in its product's own scope: it is born with the tree, and the tree and its overlay are written only while it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Governor {
    product_scope: ScopeRef,
    governed: ScopeRef,
    name: RecordName,
}

impl Governor {
    // The governor of a tree's scope or an overlay's. A product's own scope has none, and nor has a tree of a registry that governs none.
    pub fn new(registry: &Registry, product: &ProductName, scope: &ScopeRef) -> Option<Self> {
        let tree = match scope {
            ScopeRef::Tree(tree) | ScopeRef::Overlay(tree) => tree,
            ScopeRef::Product(_) | ScopeRef::Device(_) => return None,
        };
        let governing = registry.type_decl_by_id(registry.governor()?);

        Some(Self {
            product_scope: ScopeRef::Product(product.clone()),
            governed: scope.clone(),
            name: RecordName::new(governing.name(), RecordId::named(tree.as_str())),
        })
    }

    pub fn name(&self) -> &RecordName {
        &self.name
    }

    // The record in each of its forms, with what is queued for it as the queue stands. None where the slice lacks a body.
    pub(crate) fn read(
        &self,
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
    ) -> Result<Option<Records>, BodyError> {
        let named = ViewPart::Named(BTreeSet::from([self.name.clone()]));
        let source = ViewSource::read(reader, registry, handle, &self.product_scope, &named)?;
        let writings = named.writings(registry, handle, &self.product_scope);
        let queue = Queue::read(reader, registry, &writings, &Ending::none())?;

        let read = source.zip(queue);
        Ok(read.map(|(source, queue)| Records::new(registry, &source, &queue)))
    }

    // Whether the scope is yet to be born: no record that governs it is drawn, a dead one included, and the replica keeps nothing of it. A tree of another person's has no governor here, and a cursor once it was followed. None where the slice lacks what tells it.
    pub(crate) fn awaits_birth(
        &self,
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
    ) -> Result<Option<bool>, BodyError> {
        let governing = self.read(reader, registry, handle)?;

        let kept = [
            CursorRec::key(handle, &self.governed),
            KnownScope::key(handle, &self.governed),
        ];
        let kept = kept.map(|key| reader.find(&key));
        let scope = self.governed.to_string();
        let spent = Range::new([handle.as_str(), &scope].map(KeyPart::text).to_vec());
        let written = [
            KeySet::key_range(Table::SpentId, spent),
            KeySet::touching_scope(handle, &self.governed),
        ];
        let written = written.map(|written| Selection::first(written, 1, Direction::Ascending));
        let written = reader.select_all(&written);

        let (Some(governing), Some(written), false) =
            (governing, written, kept.contains(&Found::Lacking))
        else {
            return Ok(None);
        };
        let is_kept = kept.iter().any(|found| matches!(found, Found::Body(_)));
        let is_written = written.iter().any(|bodies| !bodies.is_empty());
        Ok(Some(
            governing.drawn(&self.name).is_none() && !is_kept && !is_written,
        ))
    }
}
