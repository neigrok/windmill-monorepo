use device_kit::acts::Undrafted;
use device_kit::draft::Draft;
use sync_replica::queries::arguments::ScopeType;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{Drafted, WritingDesk, WritingFunction};

use crate::drawn::RoadmapScope;
use crate::errors::{ActError, Refusal, Unreadable};
use crate::made_note::MadeNote;

// What an act came to: what it made, and what it writes and where. Nothing is written where everything stands already.
#[derive(Debug)]
pub struct Decision<M> {
    made: M,
    written: Option<(RoadmapScope, Draft)>,
    // Where the act makes the roadmap, or writes in more than one go: the note that keeps what is left.
    note: Option<MadeNote>,
}

impl<M> Decision<M> {
    pub fn new(made: M, written: Option<(RoadmapScope, Draft)>) -> Decision<M> {
        Decision {
            made,
            written,
            note: None,
        }
    }

    pub fn with_note(self, note: MadeNote) -> Decision<M> {
        Decision {
            note: Some(note),
            ..self
        }
    }

    pub fn into_parts(self) -> (M, Option<(RoadmapScope, Draft)>, Option<MadeNote>) {
        (self.made, self.written, self.note)
    }
}

impl Decision<()> {
    // What an act writes, whatever it made. It stands here once for all acts, and in `Acting::run` it stood in the library once for each.
    fn drafted(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        let Some((scope, draft)) = self.written else {
            return Ok(Drafted::new((), None));
        };
        let draft = match self.note {
            Some(note) => draft.with_device_row(&MadeNote::key(note.tree()), note.into_row()?),
            None => draft,
        };

        let gesture = draft.gesture(desk.store().registry(), &scope.reference()?)?;
        Ok(Drafted::new((), Some(gesture)))
    }
}

// Something a person does to a roadmap: it reads what it needs of the store, and decides in the same turn.
pub trait RoadmapAct: Clone {
    type Made;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError>;
}

// Mints ids for the records of one type an act makes. Each is free, and given once.
pub struct IdMint {
    scope: RoadmapScope,
    type_name: &'static str,
}

impl IdMint {
    pub fn new(scope: RoadmapScope, type_name: &'static str) -> IdMint {
        IdMint { scope, type_name }
    }

    pub fn id<I>(
        &self,
        desk: &mut WritingDesk<'_, '_>,
        read: fn(&str) -> Option<I>,
    ) -> Result<I, ActError> {
        let scope = self.scope.reference()?;
        let of_type = ScopeType::new(desk.store().registry(), scope, self.type_name)?;
        let minted = desk.mint_record_id(of_type)?.text();

        let id = minted.and_then(|minted| read(&minted));
        id.ok_or(ActError::from(Unreadable::Id {
            type_name: self.type_name,
        }))
    }
}

// An act as the store runs it.
#[derive(Clone)]
pub struct Acting<A>(A);

impl<A> Acting<A> {
    pub fn new(act: A) -> Acting<A> {
        Acting(act)
    }
}

impl<A: RoadmapAct> WritingFunction for Acting<A> {
    type Answer = Result<A::Made, Undrafted<Refusal, Unreadable>>;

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

        let (made, written, note) = decision.into_parts();
        let writes = Decision {
            made: (),
            written,
            note,
        };
        Ok(writes.drafted(desk)?.with_answer(Ok(made)))
    }
}
