use crate::errors::{BodyError, Refusal};
use crate::model::device::Device;
use crate::store::batch::StoreWrite;
use crate::store::selection::Selection;
use crate::store::slice::Slice;
use crate::views::view::View;

// What one evaluation of a decision answers.
#[derive(Debug, PartialEq)]
pub enum Decision {
    Decided(Decided),
    // What the evaluation could not go on without, and the slice it read, which goes back with the answers added.
    Lacks(Lacks, Slice),
    Refused(Refusal),
}

// Everything a decision wants done. Its writes were held against the slice it read, which went with them.
#[derive(Debug, PartialEq)]
pub struct Decided {
    writes: Vec<StoreWrite>,
}

impl Decided {
    pub(crate) fn new(writes: Vec<StoreWrite>) -> Self {
        Self { writes }
    }

    // What a store that held the slice has to apply, in order.
    pub fn writes(&self) -> &[StoreWrite] {
        &self.writes
    }
}

// What an evaluation could not go on without: every selection of the level it reached, so that one load brings them all.
#[derive(Debug, PartialEq)]
pub struct Lacks {
    rows: Vec<Selection>,
}

impl Lacks {
    pub(crate) fn new(rows: Vec<Selection>) -> Self {
        Self { rows }
    }

    pub fn rows(&self) -> &[Selection] {
        &self.rows
    }
}

// What one evaluation of a query answers. A read has no writes and no slice to give back: it borrowed the one it read.
#[derive(Debug)]
pub enum Reading {
    Answered(Answer),
    Lacks(Lacks),
    // A stored body no reading goes on past: its table and why, and nothing of the body.
    Corrupt(BodyError),
}

// What a call answers its caller.
#[derive(Debug)]
pub enum Answer {
    Device(Box<Device>),
    View(View),
}
