use sync_replica::outcome::Decided;
use sync_replica::queries::basis::Basis;

// How many turns of an engine have ended with their writes in, since it was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision(u64);

impl Revision {
    pub(crate) fn new(turns: u64) -> Self {
        Self(turns)
    }

    // How many turns ended after an earlier one and up to this.
    pub fn turns_since(self, earlier: Self) -> u64 {
        self.0.saturating_sub(earlier.0)
    }
}

// What whoever shows an answer keeps to know when to ask again: what it was made from, and the last turn it surely saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    basis: Basis,
    as_of: Revision,
}

impl Watch {
    pub(crate) fn new(basis: Basis, as_of: Revision) -> Self {
        Self { basis, as_of }
    }

    pub fn basis(&self) -> &Basis {
        &self.basis
    }

    // A reading runs beside the turns, so one that began before a turn ended may have missed it, however late its answer comes; one that began after has seen it.
    pub fn as_of(&self) -> Revision {
        self.as_of
    }
}

// An answer of the store, and the watch over it.
#[derive(Clone, Debug, PartialEq)]
pub struct Observed<A> {
    answer: A,
    watch: Watch,
}

impl<A> Observed<A> {
    pub(crate) fn new(answer: A, watch: Watch) -> Self {
        Self { answer, watch }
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

// What a turn decided, once its writes are in, and which turn it was.
#[derive(Debug)]
pub struct Settled {
    decided: Decided,
    revision: Revision,
}

impl Settled {
    pub(crate) fn new(decided: Decided, revision: Revision) -> Self {
        Self { decided, revision }
    }

    pub fn decided(&self) -> &Decided {
        &self.decided
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }
}
