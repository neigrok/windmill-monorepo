use std::collections::{BTreeMap, BTreeSet};

use crate::changes::Change;
use crate::coach::Message;
use crate::ids::{
    MessageId, RoutineId, RoutineProposalId, SetId, ThreadId, WorkoutId, WorkoutProposalId,
};
use crate::intent::{Write, Written};
use crate::movement::Movements;
use crate::proposal::{RoutineProposal, WorkoutProposal};
use crate::routine::{Routine, RoutineCreation};
use crate::values::Words;
use crate::workout::{Finish, LoggedSet, Workout};

// The alive records an intent's rules may read, each found by its id, its parent or a reference to it.
#[derive(Clone, Debug)]
pub struct Rows<'a> {
    movements: Movements<'a>,
    routines: BTreeMap<RoutineId, Routine>,
    creations: BTreeSet<RoutineId>,
    workouts: BTreeMap<WorkoutId, Workout>,
    sets: BTreeMap<SetId, LoggedSet>,
    routine_proposals: BTreeMap<RoutineProposalId, RoutineProposal>,
    workout_proposals: BTreeMap<WorkoutProposalId, WorkoutProposal>,
    messages: BTreeMap<MessageId, Message>,
}

impl<'a> Rows<'a> {
    pub fn new(movements: Movements<'a>) -> Rows<'a> {
        Rows {
            movements,
            routines: BTreeMap::new(),
            creations: BTreeSet::new(),
            workouts: BTreeMap::new(),
            sets: BTreeMap::new(),
            routine_proposals: BTreeMap::new(),
            workout_proposals: BTreeMap::new(),
            messages: BTreeMap::new(),
        }
    }

    pub fn with_routines(self, routines: Vec<Routine>) -> Rows<'a> {
        Rows {
            routines: routines.into_iter().map(|row| (row.id().clone(), row)).collect(),
            ..self
        }
    }

    pub fn with_creations(self, creations: Vec<RoutineCreation>) -> Rows<'a> {
        Rows {
            creations: creations.iter().map(|row| row.routine().clone()).collect(),
            ..self
        }
    }

    pub fn with_workouts(self, workouts: Vec<Workout>) -> Rows<'a> {
        Rows {
            workouts: workouts.into_iter().map(|row| (row.id().clone(), row)).collect(),
            ..self
        }
    }

    pub fn with_sets(self, sets: Vec<LoggedSet>) -> Rows<'a> {
        Rows {
            sets: sets.into_iter().map(|row| (row.id().clone(), row)).collect(),
            ..self
        }
    }

    pub fn with_routine_proposals(self, proposals: Vec<RoutineProposal>) -> Rows<'a> {
        Rows {
            routine_proposals: proposals.into_iter().map(|row| (row.id().clone(), row)).collect(),
            ..self
        }
    }

    pub fn with_workout_proposals(self, proposals: Vec<WorkoutProposal>) -> Rows<'a> {
        Rows {
            workout_proposals: proposals.into_iter().map(|row| (row.id().clone(), row)).collect(),
            ..self
        }
    }

    pub fn with_messages(self, messages: Vec<Message>) -> Rows<'a> {
        Rows {
            messages: messages.into_iter().map(|row| (row.id().clone(), row)).collect(),
            ..self
        }
    }

    pub fn movements(&self) -> &Movements<'a> {
        &self.movements
    }

    pub fn routine(&self, id: &RoutineId) -> Option<&Routine> {
        self.routines.get(id)
    }

    pub fn holds_creation(&self, id: &RoutineId) -> bool {
        self.creations.contains(id)
    }

    pub fn workout(&self, id: &WorkoutId) -> Option<&Workout> {
        self.workouts.get(id)
    }

    pub fn workouts_from(&self, routine: &RoutineId) -> Vec<&Workout> {
        self.workouts.values().filter(|workout| workout.routine() == Some(routine)).collect()
    }

    pub fn sets(&self) -> Vec<&LoggedSet> {
        self.sets.values().collect()
    }

    pub fn sets_in(&self, workout: &WorkoutId) -> Vec<LoggedSet> {
        self.sets.values().filter(|set| set.workout() == workout).cloned().collect()
    }

    pub fn proposals_for_routine(&self, routine: &RoutineId) -> Vec<&RoutineProposal> {
        self.routine_proposals.values().filter(|row| row.routine() == routine).collect()
    }

    pub fn proposals_for_workout(&self, workout: &WorkoutId) -> Vec<&WorkoutProposal> {
        self.workout_proposals.values().filter(|row| row.workout() == workout).collect()
    }

    pub fn routine_proposals_from(&self, thread: &ThreadId) -> Vec<&RoutineProposal> {
        self.routine_proposals
            .values()
            .filter(|row| row.proposal().source().thread() == Some(thread))
            .collect()
    }

    pub fn workout_proposals_from(&self, thread: &ThreadId) -> Vec<&WorkoutProposal> {
        self.workout_proposals
            .values()
            .filter(|row| row.proposal().source().thread() == Some(thread))
            .collect()
    }

    pub fn messages_in(&self, thread: &ThreadId) -> Vec<&Message> {
        self.messages.values().filter(|message| message.thread() == thread).collect()
    }

    // Lays a record the intent wrote over the row that was found.
    pub fn land(&mut self, written: &Written) {
        match written {
            Written::Routine { write, .. } => match write {
                Write::Created(row) | Write::Changed { joined: row, .. } => {
                    self.routines.insert(row.id().clone(), row.clone());
                }
                Write::Ended(row) => {
                    self.routines.remove(row.id());
                }
            },
            Written::Movement { write, .. } => match write {
                Write::Created(row) | Write::Changed { joined: row, .. } => {
                    self.movements.put_own(row.clone());
                }
                Write::Ended(row) => self.movements.remove_own(row.id()),
            },
            Written::Override { write, .. } => {
                if let Some(row) = write.joined() {
                    self.movements.put_override(row.clone());
                }
            }
            Written::Workout { write, .. } => match write {
                Write::Created(row) | Write::Changed { joined: row, .. } => {
                    self.workouts.insert(row.id().clone(), row.clone());
                }
                Write::Ended(row) => {
                    self.workouts.remove(row.id());
                }
            },
            Written::Set { write, .. } => match write {
                Write::Created(row) | Write::Changed { joined: row, .. } => {
                    self.sets.insert(row.id().clone(), row.clone());
                }
                Write::Ended(row) => {
                    self.sets.remove(row.id());
                }
            },
            Written::RoutineProposal { write, .. } => match write {
                Write::Created(row) | Write::Changed { joined: row, .. } => {
                    self.routine_proposals.insert(row.id().clone(), row.clone());
                }
                Write::Ended(row) => {
                    self.routine_proposals.remove(row.id());
                }
            },
            Written::WorkoutProposal { write, .. } => match write {
                Write::Created(row) | Write::Changed { joined: row, .. } => {
                    self.workout_proposals.insert(row.id().clone(), row.clone());
                }
                Write::Ended(row) => {
                    self.workout_proposals.remove(row.id());
                }
            },
            Written::Message { write, .. } => match write {
                Write::Created(row) | Write::Changed { joined: row, .. } => {
                    self.messages.insert(row.id().clone(), row.clone());
                }
                Write::Ended(row) => {
                    self.messages.remove(row.id());
                }
            },
            Written::Thread(_) | Written::Note { .. } | Written::WeighIn(_) => {}
        }
    }

    // Lays a change over the rows, so a rule that runs later reads what an earlier one decided.
    pub fn apply(&mut self, change: &Change) {
        match change {
            Change::WorkoutCreated(new) => {
                let workout = new.workout().clone();
                self.workouts.insert(workout.id().clone(), workout);
            }
            Change::WorkoutFinished { workout, finish } => {
                self.workouts
                    .entry(workout.clone())
                    .and_modify(|row| *row = row.clone().with_finish(*finish));
            }
            Change::WorkoutContinued { workout, until } => {
                self.workouts.entry(workout.clone()).and_modify(|row| {
                    let closed_by = row.finish().and_then(|finish| finish.closed_by());
                    *row = row.clone().with_finish(Finish::new(*until, closed_by));
                });
            }
            Change::WorkoutCorrected {
                workout,
                started_at,
                finish,
                name,
            } => {
                self.workouts.entry(workout.clone()).and_modify(|row| {
                    *row = row
                        .clone()
                        .with_started_at(*started_at)
                        .with_finish(*finish)
                        .with_display_name(name.clone().map(Words::into_text));
                });
            }
            Change::WorkoutPlanned { workout, plan } => {
                self.workouts
                    .entry(workout.clone())
                    .and_modify(|row| *row = row.clone().with_plan(plan.clone()));
            }
            Change::PlanRevised { workout, revision } => {
                self.workouts
                    .entry(workout.clone())
                    .and_modify(|row| *row = row.clone().with_plan_revision(*revision));
            }
            Change::WorkoutUnlinked(workout) => {
                self.workouts
                    .entry(workout.clone())
                    .and_modify(|row| *row = row.clone().without_routine());
            }

            Change::SetLogged(noted) => {
                self.sets.insert(noted.set().id().clone(), noted.set().clone());
            }
            Change::SetCorrected(correction) => {
                self.sets
                    .entry(correction.set().clone())
                    .and_modify(|row| *row = correction.corrected(row.clone()));
            }
            Change::SetEnded(set) => {
                self.sets.remove(set);
            }

            Change::RoutineCounted { routine, revision } => {
                self.routines
                    .entry(routine.clone())
                    .and_modify(|row| *row = row.clone().with_revision(*revision));
            }
            Change::RoutineCreationKept(creation) => {
                self.creations.insert(creation.routine().clone());
            }
            Change::RoutineRewritten {
                routine,
                name,
                entries,
            } => {
                self.routines.entry(routine.clone()).and_modify(|row| {
                    *row = row.clone().with_name(name.clone()).with_entries(entries.clone());
                });
            }
            Change::RoutineEnded(routine) => {
                self.routines.remove(routine);
            }

            Change::MovementRenamed { movement, aliases }
            | Change::SeedRenamed { movement, aliases } => {
                self.movements.put_aliases(movement, aliases);
            }

            Change::RoutineProposalMade { proposal, base, .. } => {
                self.routine_proposals.entry(proposal.clone()).and_modify(|row| {
                    let made = row.proposal().clone().with_base_revision(base.revision());
                    *row = row.clone().with_proposal(made);
                });
            }
            Change::RoutineProposalSettled(settlement) => {
                self.routine_proposals.entry(settlement.proposal().clone()).and_modify(|row| {
                    let settled = row.proposal().clone().with_state(settlement.state().clone());
                    *row = row.clone().with_proposal(settled);
                });
            }
            Change::RoutineProposalUnthreaded(proposal) => {
                self.routine_proposals.entry(proposal.clone()).and_modify(|row| {
                    let unthreaded = row.proposal().clone().without_thread();
                    *row = row.clone().with_proposal(unthreaded);
                });
            }
            Change::RoutineProposalEnded(proposal) => {
                self.routine_proposals.remove(proposal);
            }

            Change::WorkoutProposalMade { proposal, base } => {
                self.workout_proposals.entry(proposal.clone()).and_modify(|row| {
                    let made = row.proposal().clone().with_base_revision(base.revision());
                    *row = row.clone().with_proposal(made);
                });
            }
            Change::WorkoutProposalSettled(settlement) => {
                self.workout_proposals.entry(settlement.proposal().clone()).and_modify(|row| {
                    let settled = row.proposal().clone().with_state(settlement.state().clone());
                    *row = row.clone().with_proposal(settled);
                });
            }
            Change::WorkoutProposalUnthreaded(proposal) => {
                self.workout_proposals.entry(proposal.clone()).and_modify(|row| {
                    let unthreaded = row.proposal().clone().without_thread();
                    *row = row.clone().with_proposal(unthreaded);
                });
            }
            Change::WorkoutProposalEnded(proposal) => {
                self.workout_proposals.remove(proposal);
            }

            Change::MessageEnded(message) => {
                self.messages.remove(message);
            }
            Change::RoutineFounded { .. } | Change::NoteDated { .. } => {}
        }
    }
}
