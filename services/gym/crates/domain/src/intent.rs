use crate::body::WeighIn;
use crate::coach::{Message, MessageRegister, Thread};
use crate::errors::{RecordRef, Refusal};
use crate::ids::{RoutineProposalId, WorkoutProposalId};
use crate::movement::{MovementOverride, OwnMovement};
use crate::note::Note;
use crate::proposal::{RoutineProposal, WorkoutProposal};
use crate::routine::Routine;
use crate::workout::{LoggedSet, Workout};

// A register the server alone writes, whoever sends the intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerField {
    RoutineRevision,
    RoutineCreatedEntries,
    RoutineCreation,
    RoutineProposalBaseRevision,
    RoutineProposalBaseName,
    RoutineProposalChangeCount,
    WorkoutPlanRevision,
    WorkoutRoutineRevision,
    WorkoutProposalBaseRevision,
    WorkoutProposalChangeCount,
    NoteUpdatedAt,
}

impl ServerField {
    pub fn all() -> [ServerField; 11] {
        [
            ServerField::RoutineRevision,
            ServerField::RoutineCreatedEntries,
            ServerField::RoutineCreation,
            ServerField::RoutineProposalBaseRevision,
            ServerField::RoutineProposalBaseName,
            ServerField::RoutineProposalChangeCount,
            ServerField::WorkoutPlanRevision,
            ServerField::WorkoutRoutineRevision,
            ServerField::WorkoutProposalBaseRevision,
            ServerField::WorkoutProposalChangeCount,
            ServerField::NoteUpdatedAt,
        ]
    }

    pub fn record(self) -> &'static str {
        match self {
            ServerField::RoutineRevision | ServerField::RoutineCreatedEntries => "routine",
            ServerField::RoutineCreation => "routineCreation",
            ServerField::RoutineProposalBaseRevision
            | ServerField::RoutineProposalBaseName
            | ServerField::RoutineProposalChangeCount => "proposal",
            ServerField::WorkoutPlanRevision | ServerField::WorkoutRoutineRevision => "session",
            ServerField::WorkoutProposalBaseRevision | ServerField::WorkoutProposalChangeCount => {
                "workoutProposal"
            }
            ServerField::NoteUpdatedAt => "note",
        }
    }

    pub fn register(self) -> &'static str {
        match self {
            ServerField::RoutineRevision => "revision",
            ServerField::RoutineCreatedEntries => "createdEntries",
            ServerField::RoutineCreation => "snapshot",
            ServerField::RoutineProposalBaseRevision | ServerField::WorkoutProposalBaseRevision => {
                "baseRevision"
            }
            ServerField::RoutineProposalBaseName => "baseName",
            ServerField::RoutineProposalChangeCount | ServerField::WorkoutProposalChangeCount => {
                "changeCount"
            }
            ServerField::WorkoutPlanRevision => "planRevision",
            ServerField::WorkoutRoutineRevision => "routineRevision",
            ServerField::NoteUpdatedAt => "updatedAt",
        }
    }
}

// Who sent the intent: a person's device, or a door of the service speaking for an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Replica,
    Server,
}

// What made a record that is new: a write of its own registers, the intent's command, or the two together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Delta,
    Command,
    DeltaAndCommand,
}

// Whether the intent guards what it was written over, at the stamps those registers hold as the intent lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    Held,
    Missing,
}

// What one intent did to a record: its row as the engine joined it, beside the one that was stored.
#[derive(Clone, Debug, PartialEq)]
pub enum Write<R> {
    Created(R),
    Changed { stored: R, joined: R },
    Ended(R),
}

impl<R> Write<R> {
    pub fn stored(&self) -> Option<&R> {
        match self {
            Write::Created(_) => None,
            Write::Changed { stored, .. } | Write::Ended(stored) => Some(stored),
        }
    }

    pub fn joined(&self) -> Option<&R> {
        match self {
            Write::Created(joined) | Write::Changed { joined, .. } => Some(joined),
            Write::Ended(_) => None,
        }
    }
}

// What stands under an id a command names, whoever holds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Named<R> {
    Unknown,
    Foreign,
    Dead,
    Alive(R),
}

impl<R> Named<R> {
    pub fn alive(&self) -> Option<&R> {
        match self {
            Named::Alive(record) => Some(record),
            Named::Unknown | Named::Foreign | Named::Dead => None,
        }
    }

    // Whether a create was made before: any other record under its id keeps the id, and a deleted one does not return.
    pub fn holds(
        &self,
        named: RecordRef,
        created: &R,
        is_same: fn(&R, &R) -> bool,
    ) -> Result<bool, Refusal> {
        match self {
            Named::Unknown => Ok(false),
            Named::Alive(held) if is_same(held, created) => Ok(true),
            Named::Alive(_) | Named::Foreign => Err(Refusal::IdTaken(named)),
            Named::Dead => Err(Refusal::RecordDead(named)),
        }
    }

    // Another account's record answers as one that never was.
    pub fn standing(&self, named: RecordRef) -> Result<&R, Refusal> {
        match self {
            Named::Alive(record) => Ok(record),
            Named::Dead => Err(Refusal::RecordDead(named)),
            Named::Unknown | Named::Foreign => Err(Refusal::UnknownRecord(named)),
        }
    }
}

// What a create comes to: a record to write, or nothing more, where the one it asks for stands already.
#[derive(Clone, Debug, PartialEq)]
pub enum Creation<R> {
    New(R),
    Standing,
}

// A record an intent wrote, with what its rule asks of the write that the two rows cannot say.
#[derive(Clone, Debug, PartialEq)]
pub enum Written {
    Routine {
        write: Write<Routine>,
        is_renamed: bool,
    },
    Movement {
        write: Write<OwnMovement>,
        is_renamed: bool,
    },
    Override {
        write: Write<MovementOverride>,
        is_renamed: bool,
    },
    Workout {
        write: Write<Workout>,
        maker: Maker,
        plan_guard: Option<Guard>,
    },
    Set {
        write: Write<LoggedSet>,
        maker: Maker,
        is_redated: bool,
    },
    RoutineProposal {
        write: Write<RoutineProposal>,
        guard: Guard,
    },
    WorkoutProposal {
        write: Write<WorkoutProposal>,
        guard: Guard,
    },
    Thread(Write<Thread>),
    Message {
        write: Write<Message>,
        sent: Vec<MessageRegister>,
    },
    Note {
        write: Write<Note>,
        is_retitled: bool,
    },
    WeighIn(Write<WeighIn>),
}

impl Written {
    pub fn makes_routine_proposal(&self, id: &RoutineProposalId) -> bool {
        matches!(
            self,
            Written::RoutineProposal { write: Write::Created(made), .. } if made.id() == id
        )
    }

    pub fn makes_workout_proposal(&self, id: &WorkoutProposalId) -> bool {
        matches!(
            self,
            Written::WorkoutProposal { write: Write::Created(made), .. } if made.id() == id
        )
    }
}

// One intent as the rules read it: the records it wrote, in its order, and any register it had no right to write.
#[derive(Clone, Debug, PartialEq)]
pub struct Intent {
    origin: Origin,
    server_fields: Vec<ServerField>,
    writes: Vec<Written>,
}

impl Intent {
    pub fn new(origin: Origin, server_fields: Vec<ServerField>, writes: Vec<Written>) -> Intent {
        Intent {
            origin,
            server_fields,
            writes,
        }
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    pub fn server_fields(&self) -> &[ServerField] {
        &self.server_fields
    }

    pub fn writes(&self) -> &[Written] {
        &self.writes
    }
}
