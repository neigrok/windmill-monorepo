use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::{CommitAnswer, DecidedAnswer, LocalRefusal};

use crate::errors::StoreError;
use crate::watch::{Watch, Written};

// What a store showed, with whose it is: an act on it goes to nobody else's store.
#[derive(Clone, Debug, PartialEq)]
pub struct Held<S> {
    binding: Option<Binding>,
    shown: S,
}

impl<S> Held<S> {
    pub fn new(binding: Option<Binding>, shown: S) -> Held<S> {
        Held { binding, shown }
    }

    pub fn binding(&self) -> Option<&Binding> {
        self.binding.as_ref()
    }

    pub fn shown(&self) -> &S {
        &self.shown
    }

    pub fn into_shown(self) -> S {
        self.shown
    }

    // What else is shown of the same person's.
    pub fn with_shown(self, shown: impl FnOnce(S) -> S) -> Held<S> {
        Held {
            shown: shown(self.shown),
            ..self
        }
    }
}

// Why an act drafted nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Undrafted<R, U> {
    // A rule of the product's would be broken.
    Refused(R),
    // What the store holds of what the act is over is nothing this build knows.
    Unreadable(U),
}

// How an act ended that its store has answered. Most acts make nothing that whoever did them has to be told of.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome<R, U, M = ()> {
    // It stands in the store, or stood there already.
    Done(M),
    Refused(R),
    // The phone's own replica took it for more than it may send.
    NotTaken(LocalRefusal),
    Unreadable(U),
}

// Why the next part of what an act left to write is still to be written.
#[derive(Clone, Debug, PartialEq)]
pub enum Unwritten<U> {
    NotTaken(LocalRefusal),
    Unreadable(U),
    Failed(StoreError),
}

// An act that the store has answered.
#[derive(Debug)]
pub struct Acted<R, U, M = ()>(Written<Result<M, Undrafted<R, U>>>);

impl<R: Clone, U: Clone, M: Clone> Acted<R, U, M> {
    pub fn new(written: Written<Result<M, Undrafted<R, U>>>) -> Acted<R, U, M> {
        Acted(written)
    }

    pub fn outcome(&self) -> Outcome<R, U, M> {
        let made = match self.0.answer() {
            Err(Undrafted::Refused(refused)) => return Outcome::Refused(refused.clone()),
            Err(Undrafted::Unreadable(unreadable)) => {
                return Outcome::Unreadable(unreadable.clone());
            }
            Ok(made) => made,
        };

        let answer = self.0.decided().and_then(|decided| decided.answer());
        if let Some(DecidedAnswer::Commit(CommitAnswer::Refused(refusal))) = answer {
            return Outcome::NotTaken(refusal.clone());
        }

        Outcome::Done(made.clone())
    }

    // Whether anything was handed to the store. An act that found all as it leaves it writes nothing.
    pub fn has_written(&self) -> bool {
        self.0.decided().is_some()
    }

    // Whether an answer shown before is to be asked again.
    pub fn outdates(&self, watch: &Watch) -> bool {
        self.0.outdates(watch)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::{env, fs, process};

    use sync_core::id::{RecordId, ScopeRef};
    use sync_core::json::Json;
    use sync_replica::clock::ClockReading;
    use sync_replica::instance::presence::Presence;
    use sync_replica::queries::binding::BindingQuery;
    use sync_replica_sqlite::errors::TurnError;
    use sync_replica_sqlite::function::{
        Drafted, LentStore, ReadingFunction, WritePlan, WritingDesk, WritingFunction,
    };

    use super::*;
    use crate::draft::{Draft, RecordWrite};
    use crate::own_rows::NoOwnRows;
    use crate::store::{DataPlace, ProductStore};

    #[derive(Clone)]
    struct WhoseItIs;

    impl ReadingFunction for WhoseItIs {
        type Answer = Option<Binding>;

        fn run(self, store: &mut LentStore<'_, '_>) -> Result<Option<Binding>, TurnError> {
            store.read(&BindingQuery)
        }
    }

    // So many notes at once, each by an id of its own.
    #[derive(Clone)]
    struct AddNotes(u32);

    impl WritingFunction for AddNotes {
        type Answer = Result<(), Undrafted<(), ()>>;

        fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<Self::Answer>, TurnError> {
            let draft = (0..self.0).fold(Draft::new(), |draft, note| {
                let id = RecordId::named(&format!("big-note-{note}"));
                let title = Json::String("Big note".into());
                draft.with(RecordWrite::create("note", id).with_value("title", title))
            });

            let scope = ScopeRef::new("self/gym").unwrap();
            let gesture = draft.gesture(desk.store().registry(), &scope)?;
            Ok(Drafted::new(Ok(()), Some(gesture)))
        }
    }

    // The gym holds ten notes and no more.
    #[test]
    fn an_act_that_the_replica_does_not_take_is_not_said_to_be_done() {
        let root = env::temp_dir().join(format!("device_kit_not_taken_{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        let registry = include_str!("../../../../api-contract/gym/sync/gym.registry.json");
        let place = DataPlace::new(&root, &root);
        let store = ProductStore::new(
            &place,
            "gym",
            registry,
            Presence::new(true),
            Arc::new(NoOwnRows),
        )
        .unwrap();

        let binding = store.read(WhoseItIs).unwrap().into_parts().0;
        let moment = ClockReading::new(5000, 1000, "first boot");
        let plan = WritePlan::new(binding, moment);
        let too_many = Acted::new(store.write(plan.clone(), AddNotes(11)).unwrap());
        let ten = Acted::new(store.write(plan, AddNotes(10)).unwrap());

        let cap = LocalRefusal::Cap {
            type_name: "note".into(),
            cap: 10,
        };
        assert_eq!(too_many.outcome(), Outcome::NotTaken(cap));
        assert_eq!(ten.outcome(), Outcome::Done(()));

        drop(store);
        fs::remove_dir_all(&root).unwrap();
    }
}
