use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;

use crate::model::references::RecordName;
use crate::outcome::{Decided, StoreChange};
use crate::queries::arguments::{ScopeNames, ScopePart};
use crate::queries::view::ViewQuery;
use crate::views::view::{View, ViewKind, ViewPart};

// What is drawn of a scope's part, kept between the turns of a store by a host that would ask for it again. A decision names each record that may be drawn otherwise after it, and a record is drawn from its own row and the entries that touch it alone: so whoever reads those named anew, and no other, holds what a reading of the whole part would.
#[derive(Debug)]
pub struct KeptView {
    scope: ScopeRef,
    part: ViewPart,
    // Without the records that moved since it was read, so that nothing stays in memory of what a decision erased.
    view: Arc<View>,
    moved: BTreeSet<RecordName>,
}

impl KeptView {
    // Read by its name a record costs about ten times what it does among all the others of its scope.
    const DEARER_BY_NAME: usize = 10;
    // So few are read by name in no time, however small the view is.
    const FEW: usize = 64;

    pub fn new(of: &ScopePart, view: Arc<View>) -> Self {
        Self {
            scope: of.scope().clone(),
            part: of.view_part(),
            view,
            moved: BTreeSet::new(),
        }
    }

    pub fn is_of(&self, of: &ScopePart) -> bool {
        &self.scope == of.scope() && self.part == of.view_part()
    }

    // The view past the decision that came next; none where another replica is the active one, of which it holds nothing, or where its scope was replaced or so much of it has moved that the whole is read sooner.
    pub fn after(self, registry: &Registry, decided: &Decided) -> Option<Self> {
        if decided.replaces_active_replica() {
            return None;
        }
        let replaced = decided.change().map(StoreChange::scopes).unwrap_or_default();
        if replaced.contains(&self.scope) {
            return None;
        }

        let moved = decided.change().map(StoreChange::records).unwrap_or_default().iter();
        let here = moved.filter(|(scope, _)| scope == &self.scope).flat_map(|(_, names)| names);
        let here = here.filter(|name| self.part.holds(registry, name));
        let here: BTreeSet<RecordName> = here.cloned().collect();
        if here.is_empty() {
            return Some(self);
        }

        let moved = &self.moved | &here;
        let most = Self::FEW.max(self.view.records().len() / Self::DEARER_BY_NAME);
        if moved.len() > most {
            return None;
        }

        let view = Arc::unwrap_or_clone(self.view).without(&here);
        Some(Self {
            view: Arc::new(view),
            moved,
            ..self
        })
    }

    // What is still to be read before the view holds what the store does; none where nothing moved.
    pub fn unread(&self) -> Option<ViewQuery> {
        if self.moved.is_empty() {
            return None;
        }

        let moved = ScopeNames::new(self.scope.clone(), self.moved.clone());
        Some(ViewQuery::new(ScopePart::Named(moved), ViewKind::Drawn))
    }

    // The view once what was unread is read.
    pub fn with_read(self, read: View) -> Self {
        let view = Arc::unwrap_or_clone(self.view).with_read(read);

        Self {
            view: Arc::new(view),
            moved: BTreeSet::new(),
            ..self
        }
    }

    pub fn view(&self) -> &Arc<View> {
        &self.view
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::{RecordId, ReplicaId};
    use sync_core::json::Json;

    use super::*;
    use crate::outcome::Event;
    use crate::queue::value::Queue;
    use crate::views::view::ViewSource;

    #[test]
    fn a_view_reads_again_what_moved_in_its_scope_and_ends_with_its_replica_or_where_too_much_moved()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let scope = |scope: &str| ScopeRef::new(scope).unwrap();
        let run = |n: usize| RecordName::new("run", RecordId::named(&format!("run_{n:05}")));
        let kept = || {
            let nothing = ViewSource::new(scope("self/probe"), ViewPart::Whole, Vec::new());
            let queue = Queue::new(Vec::new());
            let view = View::new(&registry, ViewKind::Drawn, &nothing, &queue);
            KeptView::new(&ScopePart::Whole(scope("self/probe")), Arc::new(view))
        };
        let moved = |of: &str, runs: usize| {
            let runs = (0..runs).map(run);
            let change = runs.fold(StoreChange::new(), |change, run| {
                change.with_record(&scope(of), &run)
            });
            Decided::new().with_change(change)
        };
        let unread = |decided: &Decided| {
            let unread = kept().after(&registry, decided)?.unread()?;
            match unread.of() {
                ScopePart::Named(named) => Some(named.names().len()),
                ScopePart::Whole(_) | ScopePart::OneType(_) => None,
            }
        };

        let elsewhere = kept().after(&registry, &moved("tree/b_0000000a", 1)).unwrap();
        assert!(elsewhere.unread().is_none());
        assert_eq!(unread(&moved("self/probe", 64)), Some(64));
        assert!(kept().after(&registry, &moved("self/probe", 65)).is_none());

        let replica = |id: &str| ReplicaId::new(id).unwrap();
        let another_replica = Decided::new().with_events(vec![Event::ActiveReplicaChanged {
            previous: replica("rp_00000000000000000000000000000001"),
            replica: replica("rp_00000000000000000000000000000002"),
        }]);
        assert!(kept().after(&registry, &another_replica).is_none());
    }
}
