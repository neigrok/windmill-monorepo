use std::collections::BTreeSet;

use product_gym::ids::{MovementId, RoutineId, ThreadId, WorkoutId};
use product_gym::intent::{Intent, Maker, Write, Written};
use product_gym::movement::Seeds;
use product_gym::proposal::Door;
use sync_server::errors::RuleError;
use sync_server::ports::product::OwnScope;

use crate::declarations::{GymLink, GymType};
use crate::stored_rows::StoredRows;

// The records an intent's rules judge beside the ones it wrote, each found by its id or by a link the store indexes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Neighbours<'w> {
    // A set asks only that its movement is there; a line asks what its movement is loaded with too.
    logged_movements: BTreeSet<&'w MovementId>,
    planned_movements: BTreeSet<&'w MovementId>,
    kept_creations: BTreeSet<&'w RoutineId>,

    workouts_by_set: BTreeSet<&'w WorkoutId>,
    workouts_by_proposal: BTreeSet<&'w WorkoutId>,
    routines_by_proposal: BTreeSet<&'w RoutineId>,
    routines_by_workout: BTreeSet<&'w RoutineId>,
    ended_threads: BTreeSet<&'w ThreadId>,
}

impl<'w> Neighbours<'w> {
    pub fn new(intent: &'w Intent) -> Self {
        let mut neighbours = Self::default();
        for written in intent.writes() {
            neighbours.add(written);
        }
        neighbours
    }

    pub fn add(&mut self, written: &'w Written) {
        match written {
            Written::Set { write, maker, .. } => match (write, maker) {
                (Write::Created(set), Maker::Delta) => {
                    self.logged_movements.insert(set.movement());
                    self.workouts_by_set.insert(set.workout());
                }
                (Write::Created(set), Maker::Command | Maker::DeltaAndCommand) => {
                    self.logged_movements.insert(set.movement());
                }
                (Write::Changed { .. } | Write::Ended(_), _) => {}
            },

            Written::Workout {
                write, plan_guard, ..
            } => match write {
                Write::Created(_) => {}
                Write::Changed { stored, joined } => {
                    if plan_guard.is_some() {
                        let planned = joined.planned().iter();
                        self.planned_movements.extend(planned.map(|entry| entry.movement()));
                    }
                    if plan_guard.is_some() || stored.plan() != joined.plan() {
                        self.workouts_by_set.insert(joined.id());
                        self.workouts_by_proposal.insert(joined.id());
                    }
                }
                Write::Ended(workout) => {
                    self.workouts_by_set.insert(workout.id());
                    self.workouts_by_proposal.insert(workout.id());
                }
            },

            Written::Routine { write, .. } => match write {
                Write::Created(routine) => {
                    let entries = routine.entries().iter();
                    self.planned_movements.extend(entries.map(|entry| entry.movement()));
                    if routine.created_door() == Some(Door::Ask) {
                        self.kept_creations.insert(routine.id());
                    }
                }
                Write::Changed { stored, joined } => {
                    if stored.entries() != joined.entries() {
                        let entries = joined.entries().iter();
                        self.planned_movements.extend(entries.map(|entry| entry.movement()));
                    }
                    if stored.entries() != joined.entries() || stored.name() != joined.name() {
                        self.routines_by_proposal.insert(joined.id());
                    }
                }
                Write::Ended(routine) => {
                    self.routines_by_proposal.insert(routine.id());
                    self.routines_by_workout.insert(routine.id());
                }
            },

            Written::RoutineProposal { write, .. } => match write {
                Write::Created(proposal) => {
                    let lines = proposal.proposal().changes().lines().iter();
                    self.planned_movements.extend(lines.map(|line| line.movement()));
                    self.routines_by_proposal.insert(proposal.routine());
                }
                Write::Changed { .. } | Write::Ended(_) => {}
            },
            Written::WorkoutProposal { write, .. } => match write {
                Write::Created(proposal) => {
                    let lines = proposal.proposal().changes().lines().iter();
                    self.planned_movements.extend(lines.map(|line| line.movement()));
                    self.workouts_by_set.insert(proposal.workout());
                    self.workouts_by_proposal.insert(proposal.workout());
                }
                Write::Changed { .. } | Write::Ended(_) => {}
            },

            Written::Override { write, .. } => {
                if let Some(joined) = write.joined() {
                    self.logged_movements.insert(joined.movement());
                }
            }
            Written::Thread(write) => match write {
                Write::Ended(thread) => {
                    self.ended_threads.insert(thread.id());
                }
                Write::Created(_) | Write::Changed { .. } => {}
            },

            Written::Movement { .. }
            | Written::Message { .. }
            | Written::Note { .. }
            | Written::WeighIn(_) => {}
        }
    }

    pub async fn find<T, O: OwnScope<T>>(
        &self,
        rows: &mut StoredRows,
        seeds: &Seeds,
        own: &mut O,
    ) -> Result<(), RuleError> {
        rows.find_movements(&self.logged_movements, &self.planned_movements, seeds, own).await?;
        let creations = self.kept_creations.iter().map(|id| id.as_str()).collect();
        rows.find(GymType::RoutineCreation, &creations, own).await?;

        let by_set = self.workouts_by_set.iter().map(|id| id.as_str()).collect();
        rows.find_linked(GymLink::SetWorkout, &by_set, own).await?;
        let by_proposal = self.workouts_by_proposal.iter().map(|id| id.as_str()).collect();
        rows.find_linked(GymLink::WorkoutProposalWorkout, &by_proposal, own).await?;

        let by_proposal = self.routines_by_proposal.iter().map(|id| id.as_str()).collect();
        rows.find_linked(GymLink::RoutineProposalRoutine, &by_proposal, own).await?;
        let by_workout = self.routines_by_workout.iter().map(|id| id.as_str()).collect();
        rows.find_linked(GymLink::WorkoutRoutine, &by_workout, own).await?;

        let threads = self.ended_threads.iter().map(|id| id.as_str()).collect();
        rows.find_linked(GymLink::MessageThread, &threads, own).await?;
        rows.find_linked(GymLink::RoutineProposalThread, &threads, own).await?;
        rows.find_linked(GymLink::WorkoutProposalThread, &threads, own).await
    }
}
