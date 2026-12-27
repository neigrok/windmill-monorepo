use device_kit::draft::Draft;
use device_kit::watch::{Watch, Written};
use sync_replica::outcome::{CommitAnswer, DecidedAnswer, LocalRefusal};
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{Drafted, WritingDesk, WritingFunction};

use crate::drawn::RoadmapScope;
use crate::errors::{ActError, Refusal, Unreadable};

// What an act came to: what it made, and what it writes and where. Nothing is written where everything stands already.
#[derive(Debug)]
pub struct Decision<M> {
    made: M,
    written: Option<(RoadmapScope, Draft)>,
}

impl<M> Decision<M> {
    pub fn new(made: M, written: Option<(RoadmapScope, Draft)>) -> Decision<M> {
        Decision { made, written }
    }

    pub fn into_parts(self) -> (M, Option<(RoadmapScope, Draft)>) {
        (self.made, self.written)
    }
}

// Something a person does to a roadmap: it reads what it needs of the store, and decides in the same turn.
pub trait RoadmapAct {
    type Made;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError>;
}

// Why nothing was drafted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undrafted {
    Refused(Refusal),
    Unreadable(Unreadable),
}

// An act as the store runs it.
pub struct Acting<A>(A);

impl<A> Acting<A> {
    pub fn new(act: A) -> Acting<A> {
        Acting(act)
    }
}

impl<A: RoadmapAct> WritingFunction for Acting<A> {
    type Answer = Result<A::Made, Undrafted>;

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<Self::Answer>, TurnError> {
        let decision = match self.0.decide(desk) {
            Ok(decision) => decision,
            Err(ActError::Refused(refusal)) => {
                return Ok(Drafted::new(Err(Undrafted::Refused(refusal)), None));
            }
            Err(ActError::Unreadable(unreadable)) => {
                return Ok(Drafted::new(Err(Undrafted::Unreadable(unreadable)), None));
            }
            Err(ActError::Turn(error)) => return Err(error),
        };

        let (made, written) = decision.into_parts();
        let Some((scope, draft)) = written else {
            return Ok(Drafted::new(Ok(made), None));
        };
        let gesture = draft.gesture(desk.store().registry(), &scope.reference()?)?;
        Ok(Drafted::new(Ok(made), Some(gesture)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RoadmapOutcome<M> {
    // It stands in the store, or stood there already.
    Done(M),
    Refused(Refusal),
    // The phone's own replica took it for more than a roadmap holds, or than it may send.
    NotTaken(LocalRefusal),
    Unreadable(Unreadable),
}

// An act that the store has answered.
#[derive(Debug)]
pub struct Acted<M>(Written<Result<M, Undrafted>>);

impl<M: Clone> Acted<M> {
    pub fn new(written: Written<Result<M, Undrafted>>) -> Acted<M> {
        Acted(written)
    }

    pub fn outcome(&self) -> RoadmapOutcome<M> {
        let made = match self.0.answer() {
            Err(Undrafted::Refused(refusal)) => return RoadmapOutcome::Refused(refusal.clone()),
            Err(Undrafted::Unreadable(unreadable)) => {
                return RoadmapOutcome::Unreadable(*unreadable);
            }
            Ok(made) => made,
        };

        let answer = self.0.decided().and_then(|decided| decided.answer());
        if let Some(DecidedAnswer::Commit(CommitAnswer::Refused(refusal))) = answer {
            return RoadmapOutcome::NotTaken(refusal.clone());
        }

        RoadmapOutcome::Done(made.clone())
    }

    pub fn has_written(&self) -> bool {
        self.0.decided().is_some()
    }

    pub fn outdates(&self, watch: &Watch) -> bool {
        self.0.outdates(watch)
    }
}
