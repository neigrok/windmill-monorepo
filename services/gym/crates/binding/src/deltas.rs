use std::sync::Arc;

use product_gym::changes::{Change, Changes, NewWorkout, RoutineTaken, SetCorrection};
use product_gym::proposal::{ProposalState, Settlement};
use product_gym::values::Words;
use product_gym::workout::{Finish, NotedSet};
use sync_core::id::{RecordId, ScopeKey};
use sync_core::json::Json;
use sync_core::record::LifeState;
use sync_core::seq::Serial;
use sync_server::ports::product::{
    CommandDelta, CommandOutcome, Effects, ServerDelta, WriteEntry, WriteStamp,
};

use crate::declarations::{Declarations, GymType};
use crate::stored_rows::StoredRows;
use crate::wire::WireJson;

// What a rule or a command decided, as the engine writes it: each change on the registers its name says and no other.
pub struct ChangeDeltas {
    declarations: Arc<Declarations>,
}

impl ChangeDeltas {
    pub fn new(declarations: Arc<Declarations>) -> Self {
        Self { declarations }
    }

    // What a check appends to the intent it let through.
    pub fn check_effects(
        &self,
        changes: &Changes,
        rows: &StoredRows,
        scope: &ScopeKey,
    ) -> Effects<ServerDelta> {
        let mut effects = Effects::new();
        for change in changes.all() {
            effects.push(scope.clone(), self.delta(change, rows));
        }
        effects
    }

    // A command's changes, answered by the records and registers it wrote for its caller.
    pub fn answer(&self, changes: &Changes, rows: &StoredRows, scope: &ScopeKey) -> CommandOutcome {
        let answered = changes.all().iter().filter(|change| Self::is_answered(change));
        let writes = answered.map(|change| self.write_entry(&self.delta(change, rows)));
        self.answer_with(changes, writes.collect(), rows, scope)
    }

    // A command's changes beside an answer of its own.
    pub fn answer_with(
        &self,
        changes: &Changes,
        writes: Vec<WriteEntry>,
        rows: &StoredRows,
        scope: &ScopeKey,
    ) -> CommandOutcome {
        let mut effects = Effects::new();
        for change in changes.all() {
            effects.push(scope.clone(), CommandDelta::new(self.delta(change, rows)));
        }
        CommandOutcome::new(effects, writes, None)
    }

    // The records under these ids that still stand, which is all a repeat of a command is told.
    pub fn standing(&self, gym_type: GymType, ids: &[&str], rows: &StoredRows) -> Vec<WriteEntry> {
        let standing = ids.iter().filter_map(|id| rows.row(gym_type, id));
        standing.map(|row| WriteEntry::resolved(row, row.id())).collect()
    }

    // A record that ends, or a workout the server closed by itself, is no register its caller wrote.
    pub fn is_answered(change: &Change) -> bool {
        match change {
            Change::WorkoutFinished { finish, .. } => !finish.is_stale(),
            Change::SetEnded(_)
            | Change::RoutineEnded(_)
            | Change::RoutineProposalEnded(_)
            | Change::WorkoutProposalEnded(_)
            | Change::MessageEnded(_) => false,
            Change::WorkoutCreated(_)
            | Change::WorkoutContinued { .. }
            | Change::WorkoutCorrected { .. }
            | Change::WorkoutPlanned { .. }
            | Change::PlanRevised { .. }
            | Change::WorkoutUnlinked(_)
            | Change::SetLogged(_)
            | Change::SetCorrected(_)
            | Change::RoutineCounted { .. }
            | Change::RoutineFounded { .. }
            | Change::RoutineCreationKept(_)
            | Change::RoutineRewritten { .. }
            | Change::MovementRenamed { .. }
            | Change::SeedRenamed { .. }
            | Change::RoutineProposalMade { .. }
            | Change::RoutineProposalSettled(_)
            | Change::RoutineProposalUnthreaded(_)
            | Change::WorkoutProposalMade { .. }
            | Change::WorkoutProposalSettled(_)
            | Change::WorkoutProposalUnthreaded(_)
            | Change::NoteDated { .. } => true,
        }
    }

    // A new record's birth and each register written.
    pub fn write_entry(&self, delta: &ServerDelta) -> WriteEntry {
        let type_decl = delta.type_decl();
        let entry = WriteEntry::new(Arc::clone(type_decl), delta.id().clone());
        let entry = match delta.born() {
            Some(WriteStamp::Minted) => entry.with_born(WriteStamp::Minted),
            Some(WriteStamp::Carried(_)) | None => entry,
        };

        delta.registers().keys().fold(entry, |entry, field| {
            let Some(field) = type_decl.field_by_id(*field) else {
                unreachable!("a delta holds its own type's registers alone");
            };
            let Ok(entry) = entry.with_field(field, WriteStamp::Minted) else {
                unreachable!("a delta holds its own type's registers alone");
            };
            entry
        })
    }

    pub fn delta(&self, change: &Change, rows: &StoredRows) -> ServerDelta {
        match change {
            Change::WorkoutCreated(created) => self.workout_created(created),
            Change::WorkoutFinished { workout, finish } => self.written(
                self.stored(GymType::Workout, workout.as_str(), rows),
                Self::finish_registers(finish),
            ),
            Change::WorkoutContinued { workout, until } => self.written(
                self.stored(GymType::Workout, workout.as_str(), rows),
                vec![("finishedAt", WireJson::instant(*until))],
            ),
            Change::WorkoutCorrected {
                workout,
                started_at,
                finish,
                name,
            } => {
                let mut registers = vec![("startedAt", WireJson::instant(*started_at))];
                registers.extend(Self::finish_registers(finish));
                registers.push((
                    "displayName",
                    WireJson::optional_text(name.as_ref().map(Words::as_str)),
                ));
                self.written(
                    self.stored(GymType::Workout, workout.as_str(), rows),
                    registers,
                )
            }
            Change::WorkoutPlanned { workout, plan } => self.written(
                self.stored(GymType::Workout, workout.as_str(), rows),
                vec![("plan", WireJson::plan(plan))],
            ),
            Change::PlanRevised { workout, revision } => self.written(
                self.stored(GymType::Workout, workout.as_str(), rows),
                vec![("planRevision", WireJson::count(revision.count()))],
            ),
            Change::WorkoutUnlinked(workout) => self.written(
                self.stored(GymType::Workout, workout.as_str(), rows),
                vec![("routineId", Json::Null)],
            ),

            Change::SetLogged(noted) => self.set_logged(noted),
            Change::SetCorrected(correction) => self.set_corrected(correction, rows),
            Change::SetEnded(set) => self.ended(GymType::Set, set.as_str(), rows),

            Change::RoutineCounted { routine, revision } => self.written(
                self.stored(GymType::Routine, routine.as_str(), rows),
                vec![("revision", WireJson::count(revision.count()))],
            ),
            Change::RoutineFounded {
                routine,
                line_count,
            } => self.written(
                self.stored(GymType::Routine, routine.as_str(), rows),
                vec![("createdEntries", WireJson::count(*line_count))],
            ),
            Change::RoutineCreationKept(creation) => self.written(
                self.stored(GymType::RoutineCreation, creation.routine().as_str(), rows),
                vec![("snapshot", WireJson::routine_creation(creation))],
            ),
            Change::RoutineRewritten {
                routine,
                name,
                entries,
            } => self.written(
                self.stored(GymType::Routine, routine.as_str(), rows),
                vec![
                    ("name", WireJson::text(name.as_str())),
                    ("entries", WireJson::entries(entries)),
                ],
            ),
            Change::RoutineEnded(routine) => self.ended(GymType::Routine, routine.as_str(), rows),

            Change::MovementRenamed { movement, aliases } => self.written(
                self.stored(GymType::Movement, movement.as_str(), rows),
                vec![("aliases", WireJson::aliases(aliases))],
            ),
            Change::SeedRenamed { movement, aliases } => self.written(
                self.stored(GymType::MovementOverride, movement.as_str(), rows),
                vec![("aliases", WireJson::aliases(aliases))],
            ),

            Change::RoutineProposalMade {
                proposal,
                base,
                routine_name,
            } => self.written(
                self.stored(GymType::RoutineProposal, proposal.as_str(), rows),
                vec![
                    ("baseRevision", WireJson::count(base.revision().count())),
                    ("baseName", WireJson::text(routine_name.as_str())),
                    ("changeCount", WireJson::count(base.change_count())),
                ],
            ),
            Change::RoutineProposalSettled(settlement) => self.written(
                self.stored(
                    GymType::RoutineProposal,
                    settlement.proposal().as_str(),
                    rows,
                ),
                Self::settled_registers(settlement, |by| WireJson::text(by.as_str())),
            ),
            Change::RoutineProposalUnthreaded(proposal) => self.written(
                self.stored(GymType::RoutineProposal, proposal.as_str(), rows),
                vec![("threadId", Json::Null)],
            ),
            Change::RoutineProposalEnded(proposal) => {
                self.ended(GymType::RoutineProposal, proposal.as_str(), rows)
            }

            Change::WorkoutProposalMade { proposal, base } => self.written(
                self.stored(GymType::WorkoutProposal, proposal.as_str(), rows),
                vec![
                    ("baseRevision", WireJson::count(base.revision().count())),
                    ("changeCount", WireJson::count(base.change_count())),
                ],
            ),
            Change::WorkoutProposalSettled(settlement) => self.written(
                self.stored(
                    GymType::WorkoutProposal,
                    settlement.proposal().as_str(),
                    rows,
                ),
                Self::settled_registers(settlement, |by| WireJson::text(by.as_str())),
            ),
            Change::WorkoutProposalUnthreaded(proposal) => self.written(
                self.stored(GymType::WorkoutProposal, proposal.as_str(), rows),
                vec![("threadId", Json::Null)],
            ),
            Change::WorkoutProposalEnded(proposal) => {
                self.ended(GymType::WorkoutProposal, proposal.as_str(), rows)
            }

            Change::MessageEnded(message) => self.ended(GymType::Message, message.as_str(), rows),
            Change::NoteDated { note, at } => self.written(
                self.stored(GymType::Note, note.as_str(), rows),
                vec![("updatedAt", WireJson::instant(*at))],
            ),
        }
    }

    // A routine the account cannot read leaves its workout unlinked and unplanned, in so many words.
    pub fn workout_created(&self, created: &NewWorkout) -> ServerDelta {
        let workout = created.workout();
        let mut registers = vec![("startedAt", WireJson::instant(workout.started_at()))];
        if let Some(finish) = workout.finish() {
            registers.extend(Self::finish_registers(&finish));
        }

        match created.routine() {
            RoutineTaken::NoneNamed => {}
            RoutineTaken::Unreadable => {
                registers.extend([("routineId", Json::Null), ("plan", Json::Null)]);
            }
            RoutineTaken::Frozen { revision } => {
                let (Some(routine), Some(plan)) = (workout.routine(), workout.plan()) else {
                    unreachable!("a workout froze its plan as it linked its routine");
                };
                registers.extend([
                    ("routineId", WireJson::text(routine.as_str())),
                    ("historyRoutineId", WireJson::text(routine.as_str())),
                    ("plan", WireJson::plan(plan)),
                ]);
                if let Some(revision) = revision {
                    registers.push(("routineRevision", WireJson::count(revision.count())));
                }
            }
        }

        self.written(
            self.created(GymType::Workout, workout.id().as_str()),
            registers,
        )
    }

    // The engine numbers a set that comes without a number.
    pub fn set_logged(&self, noted: &NotedSet) -> ServerDelta {
        let set = noted.set();
        let delta = self.written(
            self.created(GymType::Set, set.id().as_str()),
            vec![
                ("sessionId", WireJson::text(set.workout().as_str())),
                ("exerciseId", WireJson::text(set.movement().as_str())),
                ("weightKg", WireJson::load(set.load())),
                ("reps", WireJson::count(set.reps().count())),
                ("note", WireJson::text(noted.note())),
                ("completedAt", WireJson::instant(set.completed_at())),
            ],
        );
        match set.number() {
            Some(number) => self.numbered(delta, number.count()),
            None => delta,
        }
    }

    pub fn set_corrected(&self, correction: &SetCorrection, rows: &StoredRows) -> ServerDelta {
        let mut registers = vec![
            ("weightKg", WireJson::load(correction.load())),
            ("reps", WireJson::count(correction.reps().count())),
            ("completedAt", WireJson::instant(correction.completed_at())),
        ];
        if let Some(note) = correction.note() {
            registers.push(("note", WireJson::text(note)));
        }

        let delta = self.written(
            self.stored(GymType::Set, correction.set().as_str(), rows),
            registers,
        );
        self.numbered(delta, correction.number().count())
    }

    pub fn finish_registers(finish: &Finish) -> Vec<(&'static str, Json)> {
        let closed_by = finish.closed_by().map(|closed_by| closed_by.name());
        vec![
            ("finishedAt", WireJson::instant(finish.at())),
            ("closedBy", WireJson::optional_text(closed_by)),
        ]
    }

    pub fn settled_registers<I>(
        settlement: &Settlement<I>,
        by_json: fn(&I) -> Json,
    ) -> Vec<(&'static str, Json)> {
        let mut registers = vec![
            ("state", WireJson::text(settlement.state().name())),
            ("settledAt", WireJson::instant(settlement.at())),
        ];
        match settlement.state() {
            ProposalState::Superseded { by: Some(by) } => {
                registers.push(("supersededBy", by_json(by)));
            }
            ProposalState::Superseded { by: None }
            | ProposalState::Pending
            | ProposalState::Applied
            | ProposalState::Dismissed => {}
        }
        registers
    }

    // A record that is not there yet, alive from this write.
    pub fn created(&self, gym_type: GymType, id: &str) -> ServerDelta {
        let type_decl = Arc::clone(self.declarations.type_decl(gym_type));
        ServerDelta::new(type_decl, RecordId::named(id))
            .with_born(WriteStamp::Minted)
            .with_life(LifeState::Alive, WriteStamp::Minted)
    }

    // A record that stands, by the birth its row holds; a type that has no life has none.
    pub fn stored(&self, gym_type: GymType, id: &str, rows: &StoredRows) -> ServerDelta {
        let type_decl = Arc::clone(self.declarations.type_decl(gym_type));
        let delta = ServerDelta::new(type_decl, RecordId::named(id));
        match rows.born(gym_type, id) {
            Some(born) => delta.with_born(WriteStamp::Carried(born)),
            None => delta,
        }
    }

    pub fn ended(&self, gym_type: GymType, id: &str, rows: &StoredRows) -> ServerDelta {
        self.stored(gym_type, id, rows).with_life(LifeState::Dead, WriteStamp::Minted)
    }

    pub fn written(&self, delta: ServerDelta, registers: Vec<(&'static str, Json)>) -> ServerDelta {
        let gym_type = self.declarations.gym_type(delta.type_decl());
        registers.into_iter().fold(delta, |delta, (name, value)| {
            let field = self.declarations.field(gym_type, name);
            let Ok(delta) = delta.with_register(field, value, WriteStamp::Minted) else {
                unreachable!("a change writes its own type's registers");
            };
            delta
        })
    }

    pub fn numbered(&self, delta: ServerDelta, number: u32) -> ServerDelta {
        let field = self.declarations.field(GymType::Set, "setNumber");
        let Some(serial) = Serial::new(u64::from(number)) else {
            unreachable!("a set's number counts from one");
        };
        let Ok(delta) = delta.with_serial(field, serial) else {
            unreachable!("a set's number is its serial");
        };
        delta
    }
}
