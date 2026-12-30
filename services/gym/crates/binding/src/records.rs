use product_gym::body::{Preferences, WeighIn};
use product_gym::coach::{Held, Message, Thread};
use product_gym::errors::IdError;
use product_gym::ids::{
    MessageId, MovementId, NoteId, RoutineId, RoutineProposalId, SetId, ThreadId, WorkoutId,
    WorkoutProposalId,
};
use product_gym::movement::{Aliases, MovementOverride, OwnMovement};
use product_gym::note::Note;
use product_gym::proposal::{
    Proposal, ProposalSource, ProposalState, RoutineProposal, WorkoutProposal,
};
use product_gym::routine::{Routine, RoutineCreation};
use product_gym::time::{Day, EpochMillis};
use product_gym::values::{Name, SetNumber};
use product_gym::workout::{Finish, LoggedSet, NotedSet, Workout};
use sync_core::id::ScopeKey;
use sync_core::json::Json;
use sync_core::row::Row;
use sync_server::ports::product::ProductType;
use sync_server::ports::store::RowAddress;

use crate::coach_shapes::CoachShape;
use crate::declarations::{Declarations, GymType};
use crate::errors::CodecError;
use crate::wire::WireValue;

// A record of the domain's that the engine keeps as rows of one type.
pub trait GymRecord: Sized {
    const TYPE: GymType;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError>;
}

// An engine row of the account's, read as the gym record it is; a load past today's bound reads as held.
pub struct StoredRecord<'r> {
    declarations: &'r Declarations,
    scope: &'r ScopeKey,
    row: &'r Row,
    gym_type: GymType,
}

impl<'r> StoredRecord<'r> {
    pub fn new(declarations: &'r Declarations, scope: &'r ScopeKey, row: &'r Row) -> Self {
        Self {
            declarations,
            scope,
            row,
            gym_type: declarations.gym_type(row.type_decl()),
        }
    }

    pub fn aliases(&self) -> Result<Aliases, CodecError> {
        let aliases = self.optional("aliases", WireValue::aliases)?;
        Ok(aliases.unwrap_or_else(|| Aliases::new(Vec::new())))
    }

    // The engine's serial of the set; none on a set it has yet to number.
    pub fn set_number(&self) -> Result<Option<SetNumber>, CodecError> {
        let field = self.declarations.field(GymType::Set, "setNumber");
        let Some(serial) = self.row.record().serial(field) else {
            return Ok(None);
        };

        let count = i64::try_from(serial.get()).ok();
        let number = count.and_then(|count| SetNumber::new(count).ok());
        number.map(Some).ok_or_else(|| self.unread("setNumber", "a number"))
    }

    // What a proposal of either kind says of its change, its source and its fate.
    pub fn proposal<I: Clone + PartialEq>(
        &self,
        read_id: fn(&str) -> Result<I, IdError>,
    ) -> Result<Proposal<I>, CodecError> {
        let connection = self.optional("connection", WireValue::text)?;
        let agent = self.optional("agent", WireValue::text)?;
        let source = ProposalSource::new(
            self.required("door", WireValue::door)?,
            connection.map(str::to_owned),
            agent.map(str::to_owned),
            self.optional("threadId", WireValue::thread_id)?,
        );

        let changes = self.required("changes", WireValue::diff)?;
        let summary = self.optional("summary", WireValue::text)?.unwrap_or_default();
        let proposal =
            Proposal::new(self.id(read_id)?, changes, source).with_summary(summary.to_owned());
        let proposal = match self.row.record().lattices().born() {
            Some(born) => proposal.with_created_at(EpochMillis::new(born.stamp().ms())),
            None => proposal,
        };
        let proposal = match self.optional("changeCount", WireValue::count)? {
            Some(change_count) => proposal.with_change_count(change_count),
            None => proposal,
        };
        let proposal = match self.optional("settledAt", WireValue::instant)? {
            Some(settled_at) => proposal.with_settled_at(settled_at),
            None => proposal,
        };
        let proposal = match self.optional("state", WireValue::text)? {
            Some(state) => {
                let by = self.optional("supersededBy", WireValue::text)?.map(read_id).transpose();
                let by = by.map_err(|_| self.unread("supersededBy", "a string"))?;
                let known = [
                    ProposalState::Pending,
                    ProposalState::Applied,
                    ProposalState::Dismissed,
                    ProposalState::Superseded { by },
                ];
                let held = known.into_iter().find(|known| known.name() == state);
                proposal.with_state(held.ok_or_else(|| self.unread("state", "a string"))?)
            }
            None => proposal,
        };
        match self.optional("baseRevision", WireValue::revision)? {
            Some(revision) => Ok(proposal.with_base_revision(revision)),
            None => Ok(proposal),
        }
    }

    // A register's value; none where it is unset or null, which gym's records hold alike.
    pub fn value(&self, register: &'static str) -> Option<&'r Json> {
        let field = self.declarations.field(self.gym_type, register);
        let held = self.row.record().lattices().register(field)?.value();
        (*held != Json::Null).then_some(held)
    }

    pub fn optional<V>(
        &self,
        register: &'static str,
        read: fn(WireValue<'r>) -> Option<V>,
    ) -> Result<Option<V>, CodecError> {
        let Some(held) = self.value(register) else {
            return Ok(None);
        };
        let value = read(WireValue::new(held));
        value.map(Some).ok_or_else(|| self.unread(register, held.kind()))
    }

    pub fn required<V>(
        &self,
        register: &'static str,
        read: fn(WireValue<'r>) -> Option<V>,
    ) -> Result<V, CodecError> {
        let value = self.optional(register, read)?;
        value.ok_or_else(|| self.unset(register))
    }

    pub fn id<I, E>(&self, read: fn(&str) -> Result<I, E>) -> Result<I, CodecError> {
        let id = self.row.id().to_json();
        let held = id.as_str().and_then(|id| read(id).ok());
        held.ok_or_else(|| self.unread("id", id.kind()))
    }

    pub fn unset(&self, register: &'static str) -> CodecError {
        CodecError::Unset {
            row: self.address(),
            record: self.gym_type.name(),
            register,
        }
    }

    pub fn unread(&self, register: &'static str, held: &'static str) -> CodecError {
        CodecError::Unread {
            row: self.address(),
            record: self.gym_type.name(),
            register,
            held,
        }
    }

    pub fn address(&self) -> RowAddress {
        RowAddress::new(self.scope.clone(), self.row.key())
    }
}

impl GymRecord for Routine {
    const TYPE: GymType = GymType::Routine;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let routine = Routine::new(
            record.id(RoutineId::new)?,
            record.required("name", WireValue::name)?,
            record.required("entries", WireValue::entries)?,
        );
        let routine = match record.optional("position", WireValue::count)? {
            Some(position) => routine.with_position(position),
            None => routine,
        };
        let routine = match record.optional("createdDoor", WireValue::door)? {
            Some(door) => routine.with_created_door(door),
            None => routine,
        };
        match record.optional("revision", WireValue::revision)? {
            Some(revision) => Ok(routine.with_revision(revision)),
            None => Ok(routine),
        }
    }
}

impl GymRecord for RoutineCreation {
    const TYPE: GymType = GymType::RoutineCreation;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        record.required("snapshot", WireValue::routine_creation)
    }
}

impl GymRecord for OwnMovement {
    const TYPE: GymType = GymType::Movement;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        Ok(OwnMovement::new(
            record.id(MovementId::new)?,
            record.required("name", WireValue::name)?,
            record.required("pattern", WireValue::pattern)?,
            record.required("equipment", WireValue::equipment)?,
            record.required("stepKg", WireValue::step)?,
            record.aliases()?,
        ))
    }
}

impl GymRecord for MovementOverride {
    const TYPE: GymType = GymType::MovementOverride;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        Ok(MovementOverride::new(
            record.id(MovementId::new)?,
            record.optional("name", WireValue::name)?,
            record.optional("equipment", WireValue::equipment)?,
            record.optional("loadCount", WireValue::load_count)?,
            record.aliases()?,
        ))
    }
}

impl GymRecord for Workout {
    const TYPE: GymType = GymType::Workout;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let id = record.id(WorkoutId::new)?;
        let started_at = record.required("startedAt", WireValue::instant)?;
        let routine = record.optional("routineId", WireValue::routine_id)?;
        let history_routine = record.optional("historyRoutineId", WireValue::routine_id)?;
        let display_name = record.optional("displayName", WireValue::text)?;

        let workout = Workout::new(id, started_at)
            .with_routine(routine, history_routine)
            .with_display_name(display_name.map(str::to_owned));
        let workout = match record.optional("finishedAt", WireValue::instant)? {
            Some(finished_at) => {
                let closed_by = record.optional("closedBy", WireValue::closed_by)?;
                workout.with_finish(Finish::new(finished_at, closed_by))
            }
            None => workout,
        };
        let workout = match record.optional("plan", WireValue::plan)? {
            Some(plan) => workout.with_plan(plan),
            None => workout,
        };
        match record.optional("planRevision", WireValue::revision)? {
            Some(revision) => Ok(workout.with_plan_revision(revision)),
            None => Ok(workout),
        }
    }
}

impl GymRecord for LoggedSet {
    const TYPE: GymType = GymType::Set;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let set = LoggedSet::new(
            record.id(SetId::new)?,
            record.required("sessionId", WireValue::workout_id)?,
            record.required("exerciseId", WireValue::movement_id)?,
            record.required("weightKg", WireValue::load)?,
            record.required("reps", WireValue::reps)?,
            record.required("completedAt", WireValue::instant)?,
        );
        match record.set_number()? {
            Some(number) => Ok(set.with_number(number)),
            None => Ok(set),
        }
    }
}

impl GymRecord for NotedSet {
    const TYPE: GymType = GymType::Set;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let set = LoggedSet::decode(record)?;
        let note = record.optional("note", WireValue::text)?.unwrap_or_default();
        Ok(NotedSet::new(set, note.to_owned()))
    }
}

impl GymRecord for Note {
    const TYPE: GymType = GymType::Note;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let body = record.optional("body", WireValue::text)?.unwrap_or_default();
        let order = record.optional("ord", WireValue::text)?.unwrap_or_default();

        let note = Note::new(
            record.id(NoteId::new)?,
            record.required("title", WireValue::name)?,
            body.to_owned(),
            order.to_owned(),
        );
        match record.optional("updatedAt", WireValue::instant)? {
            Some(updated_at) => Ok(note.with_updated_at(updated_at)),
            None => Ok(note),
        }
    }
}

impl GymRecord for WeighIn {
    const TYPE: GymType = GymType::WeighIn;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        Ok(WeighIn::new(
            record.id(Day::new)?,
            record.required("kg", WireValue::body_weight)?,
            record.required("recordedAt", WireValue::instant)?,
        ))
    }
}

// A preference never set is the one an account begins with.
impl GymRecord for Preferences {
    const TYPE: GymType = GymType::Preferences;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let unset = Preferences::UNSET;
        let units = record.optional("units", WireValue::units)?;
        let rest_sound = record.optional("restSound", WireValue::flag)?;
        let confirm_haptic = record.optional("confirmHaptic", WireValue::flag)?;
        let confirm_sound = record.optional("confirmSound", WireValue::flag)?;

        Ok(Preferences::new(
            units.unwrap_or(unset.units()),
            record.optional("restSeconds", WireValue::rest)?,
            rest_sound.unwrap_or(unset.rest_sound()),
            confirm_haptic.unwrap_or(unset.confirm_haptic()),
            confirm_sound.unwrap_or(unset.confirm_sound()),
        ))
    }
}

impl GymRecord for RoutineProposal {
    const TYPE: GymType = GymType::RoutineProposal;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let name = record.optional("proposedName", WireValue::name)?;
        let proposal = RoutineProposal::new(
            record.required("routineId", WireValue::routine_id)?,
            record.required("intent", WireValue::routine_intent)?,
            name.unwrap_or_else(|| Name::new("")),
            record.proposal(RoutineProposalId::new)?,
        );
        match record.optional("baseName", WireValue::name)? {
            Some(base_name) => Ok(proposal.with_base_name(base_name)),
            None => Ok(proposal),
        }
    }
}

impl GymRecord for WorkoutProposal {
    const TYPE: GymType = GymType::WorkoutProposal;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        Ok(WorkoutProposal::new(
            record.required("sessionId", WireValue::workout_id)?,
            record.proposal(WorkoutProposalId::new)?,
        ))
    }
}

impl GymRecord for Thread {
    const TYPE: GymType = GymType::Thread;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let title = record.required("title", WireValue::text)?;
        Ok(Thread::new(record.id(ThreadId::new)?, title.to_owned()))
    }
}

impl GymRecord for Message {
    const TYPE: GymType = GymType::Message;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let message = Message::new(
            record.id(MessageId::new)?,
            record.required("threadId", WireValue::thread_id)?,
            record.required("role", WireValue::role)?,
            record.required("at", WireValue::instant)?,
        );

        let message = match record.optional("replica", WireValue::text)? {
            Some(replica) => message.with_replica(replica.to_owned()),
            None => message,
        };
        let message = match record.optional("state", WireValue::message_state)? {
            Some(state) => message.with_state(state),
            None => message,
        };
        let message = match record.optional("text", WireValue::text)? {
            Some(text) => message.with_text(text.to_owned()),
            None => message,
        };
        let message = match record.value("calls") {
            Some(calls) => message.with_calls(Held::new(CoachShape::new("calls", calls).calls())),
            None => message,
        };
        match record.value("receipt") {
            Some(receipt) => {
                let receipt = CoachShape::new("receipt", receipt).receipt();
                Ok(message.with_receipt(Held::new(receipt)))
            }
            None => Ok(message),
        }
    }
}
