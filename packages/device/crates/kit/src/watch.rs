use std::sync::{Arc, Weak};

use sync_replica::outcome::Decided;
use sync_replica_sqlite::{function, watch};

use crate::turn_log::LoggedEngine;

// What whoever shows an answer keeps to know when to ask again. Each engine counts its own turns from none, so it names the engine its count is of.
#[derive(Clone, Debug)]
pub struct Watch {
    engine: Weak<LoggedEngine>,
    watch: watch::Watch,
}

impl Watch {
    // Whether the store may answer otherwise by now, under the engine it has. One of another opening of the store always may have: between the two lies a turn whose end nobody was told.
    pub(crate) fn is_outdated(&self, engine: &Arc<LoggedEngine>) -> bool {
        let is_of_this_opening = Weak::ptr_eq(&self.engine, &Arc::downgrade(engine));

        !is_of_this_opening || engine.outdates(&self.watch)
    }
}

// An answer of a product's store, and the watch over it.
#[derive(Debug)]
pub struct Observed<A> {
    answer: A,
    watch: Watch,
}

impl Observed<()> {
    pub(crate) fn new(engine: &Arc<LoggedEngine>, observed: watch::Observed<()>) -> Observed<()> {
        let engine = Arc::downgrade(engine);
        let watch = observed.into_parts().1;

        Observed {
            answer: (),
            watch: Watch { engine, watch },
        }
    }

    pub(crate) fn with_answer<A>(self, answer: A) -> Observed<A> {
        Observed {
            answer,
            watch: self.watch,
        }
    }
}

impl<A> Observed<A> {
    pub fn answer(&self) -> &A {
        &self.answer
    }

    pub fn watch(&self) -> &Watch {
        &self.watch
    }

    pub fn into_parts(self) -> (A, Watch) {
        (self.answer, self.watch)
    }

    pub fn map<B>(self, change: impl FnOnce(A) -> B) -> Observed<B> {
        Observed {
            answer: change(self.answer),
            watch: self.watch,
        }
    }
}

impl<A, E> Observed<Result<A, E>> {
    // None of a reading that failed, over which there is nothing to watch.
    pub fn ok(self) -> Option<Observed<A>> {
        let answer = self.answer.ok()?;

        Some(Observed {
            answer,
            watch: self.watch,
        })
    }
}

// What came of a product's function that writes.
#[derive(Debug)]
pub struct Written<A> {
    answer: A,
    written: function::Written<()>,
}

impl Written<()> {
    pub(crate) fn new(written: function::Written<()>) -> Written<()> {
        Written {
            answer: (),
            written,
        }
    }

    pub(crate) fn with_answer<A>(self, answer: A) -> Written<A> {
        Written {
            answer,
            written: self.written,
        }
    }
}

impl<A> Written<A> {
    // The function's answer. A commit may refuse its gesture by a rule of the device, and the answer then tells of a write that is not there.
    pub fn answer(&self) -> &A {
        &self.answer
    }

    // What the commit of its gesture decided, none where it made none.
    pub fn decided(&self) -> Option<&Decided> {
        self.written.settled().map(|settled| settled.decided())
    }
}
