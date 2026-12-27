use std::sync::{Arc, Weak};

use sync_replica::outcome::Decided;
use sync_replica_sqlite::engine::Engine;
use sync_replica_sqlite::{function, watch};

// What whoever shows an answer keeps to know when to ask again. Each engine counts its own turns from none, so it names the engine its count is of.
#[derive(Clone, Debug)]
pub struct Watch {
    engine: Weak<Engine>,
    watch: watch::Watch,
}

// An answer of a product's store, and the watch over it.
#[derive(Debug)]
pub struct Observed<A> {
    answer: A,
    watch: Watch,
}

impl<A> Observed<A> {
    pub(crate) fn new(engine: &Arc<Engine>, observed: watch::Observed<A>) -> Observed<A> {
        let (answer, watch) = observed.into_parts();
        let engine = Arc::downgrade(engine);

        Observed {
            answer,
            watch: Watch { engine, watch },
        }
    }

    pub fn answer(&self) -> &A {
        &self.answer
    }

    pub fn watch(&self) -> &Watch {
        &self.watch
    }

    pub fn into_parts(self) -> (A, Watch) {
        (self.answer, self.watch)
    }
}

// What came of a product's function that writes.
#[derive(Debug)]
pub struct Written<A> {
    engine: Weak<Engine>,
    written: function::Written<A>,
}

impl<A> Written<A> {
    pub(crate) fn new(engine: &Arc<Engine>, written: function::Written<A>) -> Written<A> {
        Written {
            engine: Arc::downgrade(engine),
            written,
        }
    }

    // The function's answer. A commit may refuse its gesture by a rule of the device, and the answer then tells of a write that is not there.
    pub fn answer(&self) -> &A {
        self.written.answer()
    }

    // What the commit of its gesture decided, none where it made none.
    pub fn decided(&self) -> Option<&Decided> {
        self.written.settled().map(|settled| settled.decided())
    }

    // Whether an answer is to be asked again after this write. One of another opening of the store always is: between the two lies a turn whose end nobody was told.
    pub fn outdates(&self, watch: &Watch) -> bool {
        let is_of_this_opening = Weak::ptr_eq(&self.engine, &watch.engine);

        !is_of_this_opening
            || self.written.settled().is_some_and(|settled| settled.outdates(&watch.watch))
    }
}
