use crate::ids::{
    MessageId, MovementId, NoteId, RoutineId, RoutineProposalId, SetId, WorkoutId,
    WorkoutProposalId,
};
use crate::intent::Named;
use crate::movement::Aliases;
use crate::plan::{Plan, PlanEntry};
use crate::proposal::Settlement;
use crate::routine::{Routine, RoutineCreation};
use crate::time::EpochMillis;
use crate::values::{HeldLoad, Name, Reps, Revision, SetNumber};
use crate::workout::{Finish, LoggedSet, Workout};

// What a new workout took from the routine it names. One the account cannot read leaves it neither link nor plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutineTaken {
    NoneNamed,
    Unreadable,
    Frozen { revision: Option<Revision> },
}

// A workout as a start or an import creates it, its plan frozen as its routine stands.
#[derive(Clone, Debug, PartialEq)]
pub struct NewWorkout {
    workout: Workout,
    routine: RoutineTaken,
}

impl NewWorkout {
    pub fn new(workout: Workout, routine: Option<&Named<Routine>>) -> NewWorkout {
        let Some(named) = routine else {
            return NewWorkout {
                workout,
                routine: RoutineTaken::NoneNamed,
            };
        };
        let Some(routine) = named.alive() else {
            return NewWorkout {
                workout,
                routine: RoutineTaken::Unreadable,
            };
        };

        let plan = Plan::new(
            routine.name().as_str().to_owned(),
            routine.entries().to_vec(),
        );
        let link = Some(routine.id().clone());
        NewWorkout {
            workout: workout.with_routine(link.clone(), link).with_plan(plan),
            routine: RoutineTaken::Frozen {
                revision: routine.revision(),
            },
        }
    }

    pub fn workout(&self) -> &Workout {
        &self.workout
    }

    pub fn routine(&self) -> RoutineTaken {
        self.routine
    }
}

// What a correction says of a set that stands: a note left out keeps the one it has.
#[derive(Clone, Debug, PartialEq)]
pub struct SetCorrection {
    set: SetId,
    number: SetNumber,
    load: HeldLoad,
    reps: Reps,
    note: Option<String>,
    completed_at: EpochMillis,
}

impl SetCorrection {
    pub fn new(
        set: SetId,
        number: SetNumber,
        load: HeldLoad,
        reps: Reps,
        note: Option<String>,
        completed_at: EpochMillis,
    ) -> SetCorrection {
        SetCorrection {
            set,
            number,
            load,
            reps,
            note,
            completed_at,
        }
    }

    pub fn set(&self) -> &SetId {
        &self.set
    }

    pub fn number(&self) -> SetNumber {
        self.number
    }

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }

    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    pub fn completed_at(&self) -> EpochMillis {
        self.completed_at
    }

    pub fn corrected(&self, set: LoggedSet) -> LoggedSet {
        let note = self.note.clone().unwrap_or_else(|| set.note().to_owned());

        set.with_number(self.number)
            .with_load(self.load)
            .with_reps(self.reps)
            .with_note(note)
            .with_completed_at(self.completed_at)
    }
}

// What a proposal was made over, frozen as it lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposalBase {
    revision: Revision,
    change_count: u32,
}

impl ProposalBase {
    pub fn new(revision: Revision, change_count: u32) -> ProposalBase {
        ProposalBase {
            revision,
            change_count,
        }
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn change_count(&self) -> u32 {
        self.change_count
    }
}

// One thing a rule or a command writes, on the registers its name says and no other.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    WorkoutCreated(NewWorkout),
    WorkoutFinished {
        workout: WorkoutId,
        finish: Finish,
    },
    // A late set moves the finish alone: who closed the workout stands.
    WorkoutContinued {
        workout: WorkoutId,
        until: EpochMillis,
    },
    WorkoutCorrected {
        workout: WorkoutId,
        started_at: EpochMillis,
        finish: Finish,
        name: Option<String>,
    },
    WorkoutPlanned {
        workout: WorkoutId,
        plan: Plan,
    },
    PlanRevised {
        workout: WorkoutId,
        revision: Revision,
    },
    WorkoutUnlinked(WorkoutId),

    SetLogged(LoggedSet),
    SetCorrected(SetCorrection),
    SetEnded(SetId),

    RoutineCounted {
        routine: RoutineId,
        revision: Revision,
    },
    // The lines a new routine began with, which its history shows whatever becomes of them.
    RoutineFounded {
        routine: RoutineId,
        line_count: u32,
    },
    RoutineCreationKept(RoutineCreation),
    RoutineRewritten {
        routine: RoutineId,
        name: Name,
        entries: Vec<PlanEntry>,
    },
    RoutineEnded(RoutineId),

    MovementRenamed {
        movement: MovementId,
        aliases: Aliases,
    },
    SeedRenamed {
        movement: MovementId,
        aliases: Aliases,
    },

    RoutineProposalMade {
        proposal: RoutineProposalId,
        base: ProposalBase,
        routine_name: Name,
    },
    RoutineProposalSettled(Settlement<RoutineProposalId>),
    RoutineProposalUnthreaded(RoutineProposalId),
    RoutineProposalEnded(RoutineProposalId),

    WorkoutProposalMade {
        proposal: WorkoutProposalId,
        base: ProposalBase,
    },
    WorkoutProposalSettled(Settlement<WorkoutProposalId>),
    WorkoutProposalUnthreaded(WorkoutProposalId),
    WorkoutProposalEnded(WorkoutProposalId),

    MessageEnded(MessageId),
    NoteDated {
        note: NoteId,
        at: EpochMillis,
    },
}

// What a rule or a command decided, in the order it was decided; outcomes merge in that order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes(Vec<Change>);

impl Changes {
    pub fn new(changes: Vec<Change>) -> Changes {
        Changes(changes)
    }

    pub fn add(&mut self, change: Change) {
        self.0.push(change);
    }

    pub fn merge(&mut self, later: Changes) {
        self.0.extend(later.0);
    }

    pub fn all(&self) -> &[Change] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
