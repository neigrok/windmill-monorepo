use product_gym::commands::edit_note::NoteEdit;
use product_gym::commands::update_movement::MovementEdit;
use product_gym::ids::{NoteId, RoutineId, WorkoutId};
use product_gym::movement::OwnMovement;
use product_gym::note::Note;
use product_gym::proposal::RoutineProposal;
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::workout::{NotedSet, Span};
use sync_core::json::{Json, ObjectBuilder};
use sync_server::ports::product::{ProductCommand, ServerDelta};

use crate::commands::dispatch::GymCommand;
use crate::declarations::GymType;
use crate::deltas::ChangeDeltas;
use crate::stored_rows::StoredRows;
use crate::wire::WireJson;

// A record a door writes for its caller as a device would, so every rule judges it alike.
#[derive(Clone, Debug, PartialEq)]
pub enum DoorWrite {
    Note(Note),
    NoteEdit(NoteEdit),
    NoteEnded(NoteId),
    Movement(OwnMovement),
    MovementEdit(MovementEdit),
    Routine(Routine),
    RoutineProposal(RoutineProposal),
    Set(NotedSet),
    WorkoutEnded(WorkoutId),
}

impl DoorWrite {
    pub fn deltas(&self, deltas: &ChangeDeltas, rows: &StoredRows) -> Vec<ServerDelta> {
        match self {
            Self::Note(note) => {
                let created = deltas.created(GymType::Note, note.id().as_str());
                let registers = vec![
                    ("title", WireJson::text(note.title().as_str())),
                    ("body", WireJson::text(note.body())),
                    ("ord", WireJson::text(note.order())),
                ];
                vec![deltas.written(created, registers)]
            }
            Self::NoteEdit(edit) => {
                let title = edit.title().map(|title| ("title", WireJson::text(title.as_str())));
                let body = edit.body().map(|body| ("body", WireJson::text(body)));
                let stored = deltas.stored(GymType::Note, edit.note().id().as_str(), rows);
                vec![deltas.written(stored, title.into_iter().chain(body).collect())]
            }
            Self::NoteEnded(note) => vec![deltas.ended(GymType::Note, note.as_str(), rows)],
            Self::Movement(movement) => {
                let created = deltas.created(GymType::Movement, movement.id().as_str());
                let registers = vec![
                    ("name", WireJson::text(movement.name().as_str())),
                    ("pattern", WireJson::text(movement.pattern().name())),
                    ("equipment", WireJson::text(movement.equipment().name())),
                    ("stepKg", WireJson::step(movement.step())),
                ];
                vec![deltas.written(created, registers)]
            }
            Self::MovementEdit(edit) => Self::movement_edited(edit, deltas, rows),
            Self::Routine(routine) => {
                let created = deltas.created(GymType::Routine, routine.id().as_str());
                let mut registers = vec![
                    ("name", WireJson::text(routine.name().as_str())),
                    ("position", WireJson::count(routine.position())),
                    ("entries", WireJson::entries(routine.entries())),
                ];
                if let Some(door) = routine.created_door() {
                    registers.push(("createdDoor", WireJson::text(door.name())));
                }
                vec![deltas.written(created, registers)]
            }
            Self::RoutineProposal(proposed) => {
                let created = deltas.created(GymType::RoutineProposal, proposed.id().as_str());
                let proposal = proposed.proposal();
                let source = proposal.source();
                let registers = vec![
                    ("routineId", WireJson::text(proposed.routine().as_str())),
                    ("intent", WireJson::text(proposed.intent().name())),
                    ("proposedName", WireJson::text(proposed.name().as_str())),
                    ("summary", WireJson::text(proposal.summary())),
                    ("changes", WireJson::diff(proposal.changes())),
                    ("door", WireJson::text(source.door().name())),
                    (
                        "connection",
                        WireJson::text(source.connection().unwrap_or_default()),
                    ),
                    ("agent", WireJson::text(source.agent().unwrap_or_default())),
                ];
                vec![deltas.written(created, registers)]
            }
            Self::Set(set) => vec![deltas.set_logged(set)],
            Self::WorkoutEnded(workout) => {
                vec![deltas.ended(GymType::Workout, workout.as_str(), rows)]
            }
        }
    }

    pub fn movement_edited(
        edit: &MovementEdit,
        deltas: &ChangeDeltas,
        rows: &StoredRows,
    ) -> Vec<ServerDelta> {
        let id = edit.movement().id().as_str();

        let own = edit.own_name().map(|name| {
            let registers = vec![("name", WireJson::text(name.as_str()))];
            deltas.written(deltas.stored(GymType::Movement, id, rows), registers)
        });

        let mut said = Vec::new();
        if let Some(name) = edit.seed_name() {
            said.push(("name", WireJson::text(name.as_str())));
        }
        if let Some(equipment) = edit.equipment() {
            said.push(("equipment", WireJson::text(equipment.name())));
        }
        if let Some(load_count) = edit.load_count() {
            said.push(("loadCount", WireJson::count(load_count.count())));
        }
        let said = (!said.is_empty())
            .then(|| deltas.written(deltas.stored(GymType::MovementOverride, id, rows), said));

        own.into_iter().chain(said).collect()
    }
}

// A write that is a command of the registry's, which alone makes a workout or ends one.
#[derive(Clone, Debug, PartialEq)]
pub enum DoorCommand {
    Start {
        workout: WorkoutId,
        started_at: EpochMillis,
        routine: Option<RoutineId>,
        joins_open: bool,
    },
    Finish {
        workout: WorkoutId,
        finished_at: EpochMillis,
    },
    Import {
        workout: WorkoutId,
        span: Span,
        routine: Option<RoutineId>,
        sets: Vec<NotedSet>,
    },
    CloseStale,
}

impl DoorCommand {
    pub fn command(&self) -> GymCommand {
        match self {
            Self::Start { .. } => GymCommand::Start,
            Self::Finish { .. } => GymCommand::Finish,
            Self::Import { .. } => GymCommand::ImportSession,
            Self::CloseStale => GymCommand::CloseStale,
        }
    }

    pub fn args(&self) -> Json {
        match self {
            Self::Start {
                workout,
                started_at,
                routine,
                joins_open,
            } => Self::with_routine(ObjectBuilder::new(), routine.as_ref())
                .str("id", workout.as_str())
                .json("startedAt", WireJson::instant(*started_at))
                .bool("joinOpenSession", *joins_open)
                .object(),
            Self::Finish {
                workout,
                finished_at,
            } => ObjectBuilder::new()
                .str("sessionId", workout.as_str())
                .json("finishedAt", WireJson::instant(*finished_at))
                .object(),
            Self::Import {
                workout,
                span,
                routine,
                sets,
            } => Self::with_routine(ObjectBuilder::new(), routine.as_ref())
                .str("id", workout.as_str())
                .json("startedAt", WireJson::instant(span.started_at()))
                .json("finishedAt", WireJson::instant(span.finished_at()))
                .json(
                    "sets",
                    Json::Array(sets.iter().map(WireJson::performed_set).collect()),
                )
                .object(),
            Self::CloseStale => ObjectBuilder::new().object(),
        }
    }

    pub fn with_routine(args: ObjectBuilder, routine: Option<&RoutineId>) -> ObjectBuilder {
        match routine {
            Some(routine) => args.str("routineId", routine.as_str()),
            None => args,
        }
    }

    pub fn intent(&self, scope: &str) -> Json {
        let command = ObjectBuilder::new()
            .str("name", self.command().name())
            .json("args", self.args())
            .object();
        ObjectBuilder::new().str("scope", scope).json("cmd", command).object()
    }
}
