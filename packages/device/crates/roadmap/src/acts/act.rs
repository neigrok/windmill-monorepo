use device_kit::acts::Undrafted;
use device_kit::draft::Draft;
use device_kit::store::Drafting;
use sync_replica::queries::arguments::ScopeType;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{Drafted, WritingDesk};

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
    // What an act writes, whatever it made. It stands here once for all acts, and in `Acting::draft` it would stand in the library once for each.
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

// An act on its way to the store, and what it answered there.
pub struct Acting<A: RoadmapAct> {
    act: A,
    answer: Option<Result<A::Made, Undrafted<Refusal, Unreadable>>>,
}

impl<A: RoadmapAct> Acting<A> {
    pub fn new(act: A) -> Acting<A> {
        Acting { act, answer: None }
    }

    pub fn into_answer(self) -> Result<A::Made, Undrafted<Refusal, Unreadable>> {
        match self.answer {
            Some(answer) => answer,
            None => unreachable!("a store that has answered has asked the act"),
        }
    }
}

impl<A: RoadmapAct> Drafting for Acting<A> {
    fn draft(&mut self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        let decision = match self.act.clone().decide(desk) {
            Ok(decision) => decision,
            Err(error) => {
                self.answer = Some(Err(error.undrafted()?));
                return Ok(Drafted::new((), None));
            }
        };

        let (made, written, note) = decision.into_parts();
        self.answer = Some(Ok(made));
        let writes = Decision {
            made: (),
            written,
            note,
        };
        writes.drafted(desk)
    }
}
