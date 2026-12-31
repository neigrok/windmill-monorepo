use std::collections::BTreeSet;
use std::mem;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeRef};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::commit_act::CommitAct;
use sync_replica::gestures::gesture::{Gesture, SaidChange};
use sync_replica::instance::value::Instance;
use sync_replica::model::head::Head;
use sync_replica::model::references::RecordName;
use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::ActRefusal;
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::basis::Basis;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::freshness::{Freshness, FreshnessQuery};
use sync_replica::queries::kept_view::KeptView;
use sync_replica::queries::pulled::PulledQuery;
use sync_replica::queries::record_id::RecordIdQuery;
use sync_replica::queries::typed_query::TypedQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::queries::whole::WholeQuery;
use sync_replica::views::pulled_scope::PulledScope;
use sync_replica::views::view::{View, ViewKind};

use crate::entropy::Entropy;
use crate::errors::TurnError;
use crate::kept_views::KeptViews;
use crate::turn::{ActSoFar, Question, Turn};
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

// What a product writes in several gestures, of one scope or more, each decided from the store as those before it would leave it. They are committed as one act once the function ends, so what it read is what its next gesture finds.
pub trait ActingFunction {
    type Answer;

    fn run(self, desk: &mut ActingDesk<'_, '_>) -> Result<Self::Answer, TurnError>;
}

// What came of an act: the function's answer with the turn its gestures were committed in, none where it staged none, or the rule of the device that refuses one of them, by which nothing of the act is written.
#[derive(Debug)]
pub enum Acted<A> {
    Written(Written<A>),
    Refused(ActRefusal),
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

    pub fn into_parts(self) -> (A, Option<Box<Gesture<SaidChange>>>) {
        (self.answer, self.gesture)
    }

    // The answer, and the gesture by itself, which is of one type whatever was answered.
    pub fn parted(self) -> (A, Drafted<()>) {
        let drafted = Drafted {
            answer: (),
            gesture: self.gesture,
        };
        (self.answer, drafted)
    }
}

impl Drafted<()> {
    pub fn with_answer<A>(self, answer: A) -> Drafted<A> {
        Drafted {
            answer,
            gesture: self.gesture,
        }
    }
}

// What came of it: the function's answer, and the turn its gesture was committed in, none where it made none. A commit may refuse the gesture by a rule of the device, and the answer then tells of a write that is not there.
#[derive(Debug)]
pub struct Written<A> {
    answer: A,
    settled: Option<Box<Settled>>,
}

impl<A> Written<A> {
    pub(crate) fn new(answer: A, settled: Option<Settled>) -> Self {
        let settled = settled.map(Box::new);
        Self { answer, settled }
    }

    pub fn answer(&self) -> &A {
        &self.answer
    }

    pub fn settled(&self) -> Option<&Settled> {
        self.settled.as_deref()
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
    // As the last turn before it left it: which scopes the engine holds open.
    instance: Instance,
    // The first question that failed. It ends the turn whatever the function makes of it: nothing is answered or written beside a store that did not answer.
    failed: Option<TurnError>,
    // What every question so far was answered from.
    basis: Basis,
    // The act its questions are read through, where the function makes one.
    act: Option<ActSoFar<'l>>,
}

impl<'l, 't> LentStore<'l, 't> {
    pub(crate) fn new(turn: &'l Turn<'t>, kept_views: &'l KeptViews, instance: Instance) -> Self {
        Self {
            turn,
            kept_views,
            instance,
            failed: None,
            basis: Basis::default(),
            act: None,
        }
    }

    // The declarations a question and a gesture are made by.
    pub fn registry(&self) -> &Registry {
        self.turn.registry()
    }

    pub fn read<Q: TypedQuery>(&mut self, query: &Q) -> Result<Q::Answer, TurnError> {
        let question = Question::new(query);
        self.answer(&question)?;

        Ok(question.into_answer())
    }

    fn answer(&mut self, question: &dyn TypedQuery<Answer = ()>) -> Result<(), TurnError> {
        self.basis = mem::take(&mut self.basis).joined(question.basis());
        let act = self.act.as_mut().filter(|act| !act.is_empty());
        let answered = self.turn.answer(act, question);
        self.heed(answered)
    }

    // What is drawn of a scope's part, as a `ViewQuery` answers it. The engine keeps the last few, so asked again after a turn it reads the records that moved and no other. Whoever is done with an answer lets it go: one still held is copied before what moved is put in it.
    pub fn drawn(&mut self, of: ScopePart) -> Result<Arc<View>, TurnError> {
        let whole = ViewQuery::new(of, ViewKind::Drawn);
        self.basis = mem::take(&mut self.basis).joined(whole.basis());

        // What an act would leave is nobody's to keep.
        let act = self.act.as_mut().filter(|act| !act.is_empty());
        let drawn = match act {
            Some(act) => self.turn.read_through(Some(act), &whole).map(Arc::new),
            None => self.up_to_date(&whole),
        };
        self.heed(drawn)
    }

    // Whether all of a scope is here, as a `WholeQuery` answers it.
    pub fn is_whole(&mut self, scope: &ScopeRef) -> Result<bool, TurnError> {
        self.read(&WholeQuery::new(scope.clone()))
    }

    // The same, with no write of the server's known to be missing since.
    pub fn has_caught_up(&mut self, scope: &ScopeRef) -> Result<bool, TurnError> {
        let binding = self.read(&BindingQuery)?;
        if binding.is_none_or(|binding| binding.account().is_none()) {
            return Ok(true);
        }

        let pulled = self.pulled(scope)?;
        Ok(pulled.is_first_complete() && pulled.clean_seq().is_some())
    }

    // How much of a scope a server has sent, as a `PulledQuery` answers it, whether or not anybody is signed in.
    pub fn pulled(&mut self, scope: &ScopeRef) -> Result<PulledScope, TurnError> {
        self.read(&PulledQuery::new(scope.clone(), self.instance.clone()))
    }

    // Whether the server tells of a scope as it changes, and if so what its clock reads at a moment of the device's.
    pub fn freshness(
        &mut self,
        scope: &ScopeRef,
        moment: &ClockReading,
    ) -> Result<Freshness, TurnError> {
        let instance = self.instance.clone();

        self.read(&FreshnessQuery::new(
            scope.clone(),
            instance,
            moment.clone(),
        ))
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

    fn mint_record_id(
        &mut self,
        query: RecordIdQuery,
        entropy: &dyn Entropy,
    ) -> Result<RecordId, TurnError> {
        let act = self.act.as_mut().filter(|act| !act.is_empty());
        self.turn.mint_record_id(act, query, entropy)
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
        instance: Instance,
        head: Head,
        entropy: &'l dyn Entropy,
    ) -> Self {
        Self {
            store: LentStore::new(turn, kept_views, instance),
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
            .and_then(|query| self.store.mint_record_id(query, self.entropy));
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

// What an acting function is lent: what a writing one is, with the store as its act so far would leave it, and the act itself, a gesture at a time.
pub struct ActingDesk<'l, 't> {
    desk: WritingDesk<'l, 't>,
}

impl<'l, 't> ActingDesk<'l, 't> {
    pub(crate) fn new(mut desk: WritingDesk<'l, 't>, act: ActSoFar<'l>) -> Self {
        desk.store.act = Some(act);
        Self { desk }
    }

    // The store through the act so far. A product's reader is handed it as it is handed the store itself.
    pub fn store(&mut self) -> &mut LentStore<'l, 't> {
        self.desk.store()
    }

    pub fn head(&self) -> &Head {
        self.desk.head()
    }

    // An id for a record of a type that mints its ids, free in its scope as the act so far would leave it. The act keeps what it gave: a scope that is not born yet takes no gesture until the record that governs it is created.
    pub fn mint_record_id(&mut self, of_type: ScopeType) -> Result<RecordId, TurnError> {
        let scope = of_type.scope().clone();
        let type_name = Box::<str>::from(of_type.type_decl().name());
        let id = self.desk.mint_record_id(of_type)?;

        if let Some(act) = &mut self.desk.store.act {
            act.add_given(scope, RecordName::new(&type_name, id.clone()));
        }
        Ok(id)
    }

    // One more gesture of the act. A rule of the device that refuses it ends the function at its next question, or the act at its commit.
    pub fn stage(&mut self, gesture: Gesture<SaidChange>) -> Result<(), TurnError> {
        let staged = match &mut self.desk.store.act {
            Some(act) => act.add_gesture(gesture).map_err(TurnError::Question),
            None => unreachable!("an acting desk is made with its act"),
        };
        self.desk.store.heed(staged)
    }

    // What the function answered with the act it made, unless a question of its failed.
    pub(crate) fn settle<A>(
        mut self,
        made: Result<A, TurnError>,
    ) -> Result<(A, CommitAct), TurnError> {
        let act = self.desk.store.act.take();
        let answer = self.desk.store.settle(made)?;
        match act {
            Some(act) => Ok((answer, act.into_commit())),
            None => unreachable!("an acting desk is made with its act"),
        }
    }
}
