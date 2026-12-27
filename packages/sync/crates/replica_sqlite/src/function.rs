use std::collections::BTreeSet;
use std::mem;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::id::RecordId;
use sync_replica::clock::ClockReading;
use sync_replica::gestures::gesture::{Gesture, SaidChange};
use sync_replica::model::head::Head;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::basis::Basis;
use sync_replica::queries::kept_view::KeptView;
use sync_replica::queries::record_id::RecordIdQuery;
use sync_replica::queries::typed_query::TypedQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::{View, ViewKind};

use crate::entropy::Entropy;
use crate::errors::TurnError;
use crate::kept_views::KeptViews;
use crate::turn::Turn;
use crate::watch::Settled;

// What a product reads of its store in several questions over one state of it, each asked in the light of those before.
pub trait ReadingFunction {
    type Answer;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError>;
}

// What a product writes, decided from what it reads in the same turn, so nothing it read has changed when its gesture is committed. It runs once.
pub trait WritingFunction {
    type Answer;

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<Self::Answer>, TurnError>;
}

// What a writing function made: its answer, and the gesture to commit, or none where nothing was to be written.
#[derive(Debug)]
pub struct Drafted<A> {
    answer: A,
    gesture: Option<Box<Gesture<SaidChange>>>,
}

impl<A> Drafted<A> {
    pub fn new(answer: A, gesture: Option<Gesture<SaidChange>>) -> Self {
        let gesture = gesture.map(Box::new);
        Self { answer, gesture }
    }

    pub(crate) fn into_parts(self) -> (A, Option<Box<Gesture<SaidChange>>>) {
        (self.answer, self.gesture)
    }
}

// What came of it: the function's answer, and the turn its gesture was committed in, none where it made none. A commit may refuse the gesture by a rule of the device, and the answer then tells of a write that is not there.
#[derive(Debug)]
pub struct Written<A> {
    answer: A,
    settled: Option<Settled>,
}

impl<A> Written<A> {
    pub(crate) fn new(answer: A, settled: Option<Settled>) -> Self {
        Self { answer, settled }
    }

    pub fn answer(&self) -> &A {
        &self.answer
    }

    pub fn settled(&self) -> Option<&Settled> {
        self.settled.as_ref()
    }
}

// The binding a write was planned under and its one moment, which the gate and the commit are both held to.
#[derive(Clone, Debug)]
pub struct WritePlan {
    planned: Option<Binding>,
    moment: ClockReading,
}

impl WritePlan {
    pub fn new(planned: Option<Binding>, moment: ClockReading) -> Self {
        Self { planned, moment }
    }

    pub fn planned(&self) -> Option<&Binding> {
        self.planned.as_ref()
    }

    pub fn moment(&self) -> &ClockReading {
        &self.moment
    }
}

// The store as one turn finds it, lent to a product's function for its questions.
pub struct LentStore<'l, 't> {
    turn: &'l Turn<'t>,
    kept_views: &'l KeptViews,
    // The first question that failed. It ends the turn whatever the function makes of it: nothing is answered or written beside a store that did not answer.
    failed: Option<TurnError>,
    // What every question so far was answered from.
    basis: Basis,
}

impl<'l, 't> LentStore<'l, 't> {
    pub(crate) fn new(turn: &'l Turn<'t>, kept_views: &'l KeptViews) -> Self {
        Self {
            turn,
            kept_views,
            failed: None,
            basis: Basis::default(),
        }
    }

    // The declarations a question and a gesture are made by.
    pub fn registry(&self) -> &Registry {
        self.turn.registry()
    }

    pub fn read<Q: TypedQuery>(&mut self, query: &Q) -> Result<Q::Answer, TurnError> {
        self.basis = mem::take(&mut self.basis).joined(query.basis());
        let answered = self.turn.read(query);
        self.heed(answered)
    }

    // What is drawn of a scope's part, as a `ViewQuery` answers it. The engine keeps the last few, so asked again after a turn it reads the records that moved and no other. Whoever is done with an answer lets it go: one still held is copied before what moved is put in it.
    pub fn drawn(&mut self, of: ScopePart) -> Result<Arc<View>, TurnError> {
        let whole = ViewQuery::new(of, ViewKind::Drawn);
        self.basis = mem::take(&mut self.basis).joined(whole.basis());

        let drawn = self.up_to_date(&whole);
        self.heed(drawn)
    }

    fn up_to_date(&self, whole: &ViewQuery) -> Result<Arc<View>, TurnError> {
        let of = whole.of();
        let at = self.turn.begins_at()?;

        let kept = match self.kept_views.take(of, at) {
            Some(kept) => match kept.unread() {
                Some(unread) => kept.with_read(self.turn.read(&unread)?),
                None => kept,
            },
            None => KeptView::new(of, Arc::new(self.turn.read(whole)?)),
        };

        let view = Arc::clone(kept.view());
        self.kept_views.keep(of, at, kept);
        Ok(view)
    }

    pub(crate) fn heed<A>(&mut self, answered: Result<A, TurnError>) -> Result<A, TurnError> {
        answered.inspect_err(|error| {
            self.failed.get_or_insert_with(|| error.clone());
        })
    }

    pub(crate) fn basis(&self) -> &Basis {
        &self.basis
    }

    // What the function made, unless a question of its failed.
    pub(crate) fn settle<A>(self, made: Result<A, TurnError>) -> Result<A, TurnError> {
        match self.failed {
            Some(error) => Err(error),
            None => made,
        }
    }
}

// What a writing function is lent: the store, the head it writes under, and ids for the records it creates.
pub struct WritingDesk<'l, 't> {
    store: LentStore<'l, 't>,
    head: Head,
    entropy: &'l dyn Entropy,
    // The ids given in this turn, so none is given twice.
    given: BTreeSet<Box<str>>,
}

impl<'l, 't> WritingDesk<'l, 't> {
    pub(crate) fn new(
        turn: &'l Turn<'t>,
        kept_views: &'l KeptViews,
        head: Head,
        entropy: &'l dyn Entropy,
    ) -> Self {
        Self {
            store: LentStore::new(turn, kept_views),
            head,
            entropy,
            given: BTreeSet::new(),
        }
    }

    pub fn store(&mut self) -> &mut LentStore<'l, 't> {
        &mut self.store
    }

    // The replica the write goes to, its actor and its moment.
    pub fn head(&self) -> &Head {
        &self.head
    }

    // An id for a record of a type that mints its ids, free in its scope and given to no other record of this write.
    pub fn mint_record_id(&mut self, of_type: ScopeType) -> Result<RecordId, TurnError> {
        let query = RecordIdQuery::new(of_type, self.given.clone(), Vec::new());
        let minted = query
            .map_err(TurnError::Question)
            .and_then(|query| self.store.turn.mint_record_id(query, self.entropy));
        let id = self.store.heed(minted)?;

        self.given.extend(id.text());
        Ok(id)
    }

    pub(crate) fn settle<A>(
        self,
        drafted: Result<Drafted<A>, TurnError>,
    ) -> Result<Drafted<A>, TurnError> {
        self.store.settle(drafted)
    }
}
