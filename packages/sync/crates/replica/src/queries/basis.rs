use std::collections::BTreeSet;

use sync_core::id::ScopeRef;

use crate::model::references::RecordName;
use crate::outcome::{Decided, StoreChange};

// One part of what a replica shows, as a decision's change names what moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BasisPart {
    // Everything, with what the instance holds and no change names.
    Store,
    // Whose the active replica is: its id, and the account it is bound to.
    Binding,
    // Whether all of a scope is here.
    Arrival(ScopeRef),
    Scope(ScopeRef),
    Type(ScopeRef, Box<str>),
    Records(ScopeRef, BTreeSet<RecordName>),
    // A product's rows on the device: those under the keys named, or any of them.
    DeviceRows(Box<str>, Option<BTreeSet<Box<str>>>),
    // The entries of the queue, whichever scope they write. What is stored leaves out what is held, so an answer of it stands on them beside its records: a hold that ends moves it and no record that is drawn.
    Queue,
    Notices,
}

// What an answer was made from, so whoever shows it knows of each decision after it whether to ask again. It may name more than the answer took and never less.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Basis {
    parts: Vec<BasisPart>,
}

impl Basis {
    pub fn with(mut self, part: BasisPart) -> Self {
        if !self.parts.contains(&part) {
            self.parts.push(part);
        }
        self
    }

    // What this and another answer were made from together.
    pub fn joined(self, other: Self) -> Self {
        other.parts.into_iter().fold(self, Self::with)
    }

    // Whether an answer made from it before a decision may differ after it.
    pub fn is_touched_by(&self, decided: &Decided) -> bool {
        if decided.replaces_active_replica() {
            return !self.parts.is_empty();
        }

        let nothing = StoreChange::new();
        let change = decided.change().unwrap_or(&nothing);
        let moved = |scope: &ScopeRef| {
            let records = change.records().iter().find(|(moved, _)| moved == scope);
            records.map(|(_, records)| records)
        };
        let replaced = |scope: &ScopeRef| change.scopes().contains(scope);

        self.parts.iter().any(|part| match part {
            BasisPart::Store => true,
            BasisPart::Binding => decided.binds_active_replica(),
            BasisPart::Arrival(scope) => decided.arrived().contains(scope) || replaced(scope),
            BasisPart::Scope(scope) | BasisPart::Type(scope, _) | BasisPart::Records(scope, _)
                if replaced(scope) =>
            {
                true
            }
            BasisPart::Scope(scope) => moved(scope).is_some(),
            BasisPart::Type(scope, type_name) => moved(scope)
                .is_some_and(|records| records.iter().any(|name| name.type_name() == &**type_name)),
            BasisPart::Records(scope, names) => {
                moved(scope).is_some_and(|records| !records.is_disjoint(names))
            }
            BasisPart::DeviceRows(product, None) => change.rows().contains_key(product),
            BasisPart::DeviceRows(product, Some(keys)) => {
                change.rows().get(product).is_some_and(|moved| !moved.is_disjoint(keys))
            }
            BasisPart::Queue => !change.entries().is_empty() || !change.ended().is_empty(),
            BasisPart::Notices => !change.notices().is_empty(),
        })
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::{RecordId, ReplicaId};

    use super::*;
    use crate::outcome::{DecidedAnswer, Event, SignedIn};

    #[test]
    fn an_answer_is_touched_by_what_it_was_made_from_and_by_no_neighbour_of_it() {
        let scope = |scope: &str| ScopeRef::new(scope).unwrap();
        let card = |id: &str| RecordName::new("card", RecordId::named(id));
        let keys = |key: &str| Some(BTreeSet::from([Box::from(key)]));
        let parts = [
            BasisPart::Store,
            BasisPart::Binding,
            BasisPart::Arrival(scope("self/probe")),
            BasisPart::Scope(scope("self/probe")),
            BasisPart::Scope(scope("tree/b_0000000a")),
            BasisPart::Type(scope("self/probe"), "card".into()),
            BasisPart::Type(scope("self/probe"), "tag".into()),
            BasisPart::Records(scope("self/probe"), BTreeSet::from([card("card0001")])),
            BasisPart::Records(scope("self/probe"), BTreeSet::from([card("card0002")])),
            BasisPart::DeviceRows("probe".into(), None),
            BasisPart::DeviceRows("probe".into(), keys("rack")),
            BasisPart::DeviceRows("probe".into(), keys("picture:big_task")),
            BasisPart::Queue,
            BasisPart::Notices,
        ];
        let touched = |decided: Decided| -> Vec<usize> {
            let bases = parts.iter().map(|part| Basis::default().with(part.clone()));
            let touched = bases.enumerate().filter(|(_, basis)| basis.is_touched_by(&decided));
            touched.map(|(place, _)| place).collect()
        };

        let one_card_and_one_row = StoreChange::new()
            .with_record(&scope("self/probe"), &card("card0001"))
            .with_row("probe", "rack");
        let whole_scope = StoreChange::new().with_scope(&scope("self/probe"));
        let signed_in = DecidedAnswer::SignedIn(SignedIn::complete(Vec::new()));
        let replica = |id: &str| ReplicaId::new(id).unwrap();
        let another_replica = Event::ActiveReplicaChanged {
            previous: replica("rp_00000000000000000000000000000001"),
            replica: replica("rp_00000000000000000000000000000002"),
        };

        assert_eq!(touched(Decided::new()), [0]);
        assert_eq!(
            touched(Decided::new().with_change(one_card_and_one_row)),
            [0, 3, 5, 7, 9, 10]
        );
        assert_eq!(
            touched(Decided::new().with_change(whole_scope)),
            [0, 2, 3, 5, 6, 7, 8]
        );
        assert_eq!(touched(Decided::new().with_answer(signed_in)), [0, 1]);
        assert_eq!(
            touched(Decided::new().with_arrived(vec![scope("self/probe")])),
            [0, 2]
        );
        assert_eq!(
            touched(Decided::new().with_events(vec![another_replica])),
            (0..parts.len()).collect::<Vec<_>>()
        );
    }
}
