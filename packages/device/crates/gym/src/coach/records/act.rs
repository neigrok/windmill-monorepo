use std::convert::Infallible;

use device_coach::changes::Changes;
use device_kit::acts::Undrafted;
use device_kit::draft::Draft;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{Drafted, WritingDesk, WritingFunction};

use crate::errors::{ReadError, Unreadable};
use crate::records::GymScope;

// What an act came to: what it made known, and what it writes. Nothing is written where everything stands already.
#[derive(Debug)]
pub struct Decision<M> {
    made: M,
    draft: Draft,
}

impl<M> Decision<M> {
    pub fn new(made: M, draft: Draft) -> Decision<M> {
        Decision { made, draft }
    }

    pub fn unchanged(made: M) -> Decision<M> {
        Decision::new(made, Draft::new())
    }

    pub fn into_parts(self) -> (M, Draft) {
        (self.made, self.draft)
    }
}

impl Decision<()> {
    // What an act writes, whatever it made known. It stands here once for all acts, and in `Acting::run` it stood in the library once for each.
    fn drafted(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        if self.draft.is_empty() {
            return Ok(Drafted::new((), None));
        }

        let gym = GymScope::new()?;
        let gesture = self.draft.gesture(desk.store().registry(), gym.scope())?;
        Ok(Drafted::new((), Some(gesture)))
    }
}

// Something done to Coach's own records: it reads what it needs of the store, and decides in the same turn. A rule that refuses it is a part of what it makes known.
pub trait CoachAct: Clone {
    type Made;

    const CHANGES: Changes;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ReadError>;
}

// An act as the store runs it.
#[derive(Clone)]
pub struct Acting<A>(A);

impl<A> Acting<A> {
    pub fn new(act: A) -> Acting<A> {
        Acting(act)
    }
}

impl<A: CoachAct> WritingFunction for Acting<A> {
    type Answer = Result<A::Made, Undrafted<Infallible, Unreadable>>;

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<Self::Answer>, TurnError> {
        let (made, draft) = match ReadError::answered(self.0.decide(desk))? {
            Ok(decision) => decision.into_parts(),
            Err(unreadable) => {
                return Ok(Drafted::new(Err(Undrafted::Unreadable(unreadable)), None));
            }
        };

        let writes = Decision::new((), draft);
        Ok(writes.drafted(desk)?.with_answer(Ok(made)))
    }
}
