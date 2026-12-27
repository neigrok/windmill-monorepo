use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::GestureId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::replica_meta::Replicas;
use crate::queries::arguments::ScopeNames;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// The gestures that wrote records named in a scope and were never sent: what a save made signed out replaces, so that one write of a record waits for a sign-in and not one for each pause in writing. Once an account holds the replica there are none: what was sent is replaced by nothing.
#[derive(Debug)]
pub struct UnsentWritesQuery {
    named: ScopeNames,
}

impl UnsentWritesQuery {
    pub const NAME: &'static str = "unsentWrites";

    pub fn new(named: ScopeNames) -> Self {
        Self { named }
    }

    // Its arguments: the scope, and the names of the records, each a type and an id.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["names", "scope"]));
        let members = members.ok_or(FrameFault::shape(
            "args",
            "a scope and the names of records",
        ))?;

        let named = ScopeNames::decode(members)?;
        Ok(Self::new(named))
    }
}

impl TypedQuery for UnsentWritesQuery {
    type Answer = UnsentWrites;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    // It asks whether anybody signed in to the replica too, which no change names.
    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Store)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // Only a replica nobody signed in to holds a queue that was never sent, and a store of no active replica holds none.
        let anonymous = replicas.active().filter(|active| active.state().account().is_none());
        let Some(active) = anonymous else {
            return Ok(UnsentWrites::default());
        };
        let handle = active.handle();
        let scope = self.named.scope();

        // The entries that touch each record named in the scope it lives in, as a read of the record by its name asks: no other entry of the scope is loaded.
        let names = self.named.names().iter();
        let touching: Vec<KeySet> = names
            .map(|name| KeySet::touching_in(handle, name.type_name(), name.id(), scope))
            .collect();
        let Some(queue) = Queue::read(reader, registry, &touching, &Ending::none())? else {
            return Err(Stopped::Lacking);
        };

        let writes = UnsentWrites::new(&queue, &self.named);
        Ok(writes)
    }
}

// What `unsentWrites` answers: the gestures whose unsent entries write a record named, oldest first and each once. A supersede replaces a gesture whole, so a gesture of several entries is answered where one of them writes the record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnsentWrites {
    gestures: Vec<GestureId>,
}

impl UnsentWrites {
    // Of the entries a queue holds, those of the scope asked that were never sent and whose own deltas write a record named. A prediction, a guard and a reference write nothing a save replaces, and neither does an entry of another scope.
    pub(crate) fn new(queue: &Queue, named: &ScopeNames) -> Self {
        let writing = queue.entries().iter().filter(|entry| {
            let intent = entry.intent();
            let mut written = intent.written().iter();
            let names_one = written.any(|delta| named.names().contains(delta.name()));

            entry.is_unsent() && intent.scope() == named.scope() && names_one
        });

        let mut answered = BTreeSet::new();
        let gestures = writing.map(|entry| entry.intent().gesture());
        let gestures = gestures.filter(|gesture| answered.insert(*gesture));

        Self {
            gestures: gestures.cloned().collect(),
        }
    }

    pub fn gestures(&self) -> &[GestureId] {
        &self.gestures
    }

    // Its form where it leaves the library, which no step of the corpus answers: the gesture ids, as a product's kit reads them.
    pub fn canonical(&self) -> Canonical {
        let gestures = self.gestures.iter().map(|gesture| Json::String(gesture.as_str().into()));
        Canonical::new(&Json::Array(gestures.collect()))
    }
}
