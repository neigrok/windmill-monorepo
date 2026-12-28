use product_gym::coach::{Created, CreatedKind, Thread};
use product_gym::ids::{
    MessageId, MovementId, RoutineProposalId, ThreadId, WorkoutId, WorkoutProposalId,
};
use product_gym::movement::{Movement, Seeds};
use product_gym::note::Note;
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::values::Name;
use sync_replica_sqlite::function::LentStore;

use crate::catalogue::{Catalogue, FormerNames};
use crate::coach::records::coach_message::CoachMessage;
use crate::errors::{ReadError, Unreadable};
use crate::proposals::board::{ProposalBoard, ProposalCard};
use crate::proposals::decision::ProposalName;
use crate::proposals::held::HeldProposals;
use crate::records::{GymScope, GymView, StoredRecord};
use crate::routines::Routines;

// Which message was said where and when, without its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    message: MessageId,
    thread: ThreadId,
    at: EpochMillis,
}

impl Said {
    pub fn new(message: MessageId, thread: ThreadId, at: EpochMillis) -> Said {
        Said {
            message,
            thread,
            at,
        }
    }

    pub fn message(&self) -> &MessageId {
        &self.message
    }

    pub fn thread(&self) -> &ThreadId {
        &self.thread
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }
}

// Something a call of Coach's made, as it stands now.
#[derive(Clone, Debug, PartialEq)]
pub enum Made {
    Routine(Routine),
    Movement(Movement),
    Note(Note),
    Proposal(Box<ProposalCard>),
    // A proposal is told of even where it is there no more.
    GoneProposal,
}

// The gym beside a conversation, all of one reading: what the calls of its answers read and made is looked up in it.
#[derive(Clone, Debug)]
pub struct RoomRecords {
    drawn: GymView,
    catalogue: Catalogue,
    proposals: ProposalBoard,
    is_whole: bool,
}

impl RoomRecords {
    pub fn read(
        store: &mut LentStore<'_, '_>,
        seeds: &Seeds,
        now: EpochMillis,
    ) -> Result<RoomRecords, ReadError> {
        let drawn = GymView::drawn(store)?;
        let former_names = FormerNames::read(store)?;
        let held = HeldProposals::read(store, seeds, now)?;
        let is_whole = GymScope::new()?.is_whole(store)?;

        Ok(RoomRecords {
            catalogue: Catalogue::shown(&drawn, seeds, &former_names)?,
            proposals: ProposalBoard::shown(&held, is_whole)?,
            drawn,
            is_whole,
        })
    }

    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    pub fn threads(&self) -> Result<Vec<Thread>, Unreadable> {
        self.drawn.records(GymScope::THREAD, StoredRecord::thread)
    }

    // Every message of every conversation, without its words.
    pub fn said(&self) -> Result<Vec<Said>, Unreadable> {
        self.drawn.records(GymScope::MESSAGE, StoredRecord::said)
    }

    // The messages whole, in the order they were said.
    pub fn messages(&self, said: &[Said]) -> Result<Vec<CoachMessage>, Unreadable> {
        let mut messages: Vec<CoachMessage> = Vec::new();
        for said in said {
            let id = said.message().as_str();
            let named = self.drawn.named(GymScope::MESSAGE, id, StoredRecord::message)?;
            messages.extend(named.alive().cloned());
        }

        messages.sort_by(|one, other| one.message().compare_said(other.message()));
        Ok(messages)
    }

    // None of what the person deleted since.
    pub fn made(&self, created: &Created) -> Result<Option<Made>, Unreadable> {
        let id = created.id();

        Ok(match created.kind() {
            CreatedKind::Routine => {
                let routine = self.drawn.named(GymScope::ROUTINE, id, StoredRecord::routine)?;
                routine.alive().cloned().map(Made::Routine)
            }
            CreatedKind::Movement => {
                let movement = MovementId::new(id).ok();
                let movement = movement.and_then(|id| self.catalogue.find(&id));
                movement.cloned().map(Made::Movement)
            }
            CreatedKind::Note => {
                let note = self.drawn.named(GymScope::NOTE, id, StoredRecord::note)?;
                note.alive().cloned().map(Made::Note)
            }
            CreatedKind::RoutineProposal => {
                Some(self.proposal(RoutineProposalId::new(id).ok().map(ProposalName::Routine)))
            }
            CreatedKind::WorkoutProposal => {
                Some(self.proposal(WorkoutProposalId::new(id).ok().map(ProposalName::Workout)))
            }
        })
    }

    pub fn note_count(&self) -> Result<usize, Unreadable> {
        Ok(self.drawn.records(GymScope::NOTE, StoredRecord::note)?.len())
    }

    // In the order the room shows them.
    pub fn routine_names(&self) -> Result<Vec<Name>, Unreadable> {
        let routines = self.drawn.records(GymScope::ROUTINE, StoredRecord::routine)?;
        let routines = Routines::new(routines);

        Ok(routines.all().iter().map(Routine::name).cloned().collect())
    }

    // When a workout began. None of one that is gone.
    pub fn began(&self, workout: &WorkoutId) -> Result<Option<EpochMillis>, Unreadable> {
        let read = StoredRecord::workout;
        let workout = self.drawn.named(GymScope::WORKOUT, workout.as_str(), read)?;

        Ok(workout.alive().map(|stored| stored.workout().started_at()))
    }

    fn proposal(&self, name: Option<ProposalName>) -> Made {
        match name.and_then(|name| self.proposals.find(&name)) {
            Some(card) => Made::Proposal(Box::new(card.clone())),
            None => Made::GoneProposal,
        }
    }
}
