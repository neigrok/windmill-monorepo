use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use device_coach::asked::SentPicture;
use product_gym::body::{BodyWeight, WeighIn};
use product_gym::coach::{Held, Message, MessageState, Role, Thread};
use product_gym::errors::{IdError, ShapeError};
use product_gym::ids::{
    MessageId, MovementId, NoteId, RoutineId, RoutineProposalId, SetId, ThreadId, WorkoutId,
    WorkoutProposalId,
};
use product_gym::intent::Named;
use product_gym::movement::{
    Aliases, Equipment, LoadCount, MovementOverride, OwnMovement, Pattern, Step,
};
use product_gym::note::Note;
use product_gym::plan::{Plan, PlanEntry, SetTarget, Targets};
use product_gym::proposal::{
    Diff, DiffLine, Door, LineChange, Proposal, ProposalSource, ProposalState, RoutineIntent,
    RoutineProposal, WorkoutProposal,
};
use product_gym::routine::Routine;
use product_gym::time::{Day, EpochMillis};
use product_gym::values::{HeldLoad, Name, Reps, RestSeconds, Revision, SetNumber, TargetReps};
use product_gym::workout::{ClosedBy, Finish, LoggedSet, NotedSet, Workout};
use sync_core::id::{RecordId, ScopeRef};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_core::record::Record;
use sync_replica::errors::FrameFault;
use sync_replica::model::references::RecordName;
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::referring::ReferringQuery;
use sync_replica::queries::undo_offers::UndoOffersQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::{View, ViewKind};
use sync_replica_sqlite::function::LentStore;

use crate::coach::records::call_register::CallRegister;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::room::room_records::Said;
use crate::errors::{ReadError, Unreadable};
use crate::rest::RestPreference;
use crate::workout::log::StoredWorkout;

// The gym's one scope, and the names its records stand under.
pub struct GymScope {
    scope: ScopeRef,
}

impl GymScope {
    pub const PRODUCT: &'static str = "gym";
    pub const ROUTINE: &'static str = "routine";
    pub const OWN_MOVEMENT: &'static str = "exercise";
    pub const MOVEMENT_OVERRIDE: &'static str = "exerciseName";
    pub const WORKOUT: &'static str = "session";
    pub const SET: &'static str = "set";
    pub const NOTE: &'static str = "note";
    pub const THREAD: &'static str = "thread";
    pub const MESSAGE: &'static str = "message";
    pub const ROUTINE_PROPOSAL: &'static str = "proposal";
    pub const WORKOUT_PROPOSAL: &'static str = "workoutProposal";
    // What a routine was as Coach made it, under the routine's own id.
    pub const ROUTINE_CREATION: &'static str = "routineCreation";
    // Keyed by its day.
    pub const WEIGH_IN: &'static str = "weighin";
    // One record, which goes by the name of its type.
    pub const PREFERENCES: &'static str = "prefs";
    // The kind of the phone's own rows of how a workout is gone through, one a workout.
    pub const WALK: &'static str = "rack";
    // The phone's own row of the names movements went by.
    pub const FORMER_NAMES: &'static str = "rack:catalogue";
    // The phone's own row of the workouts that were discarded on it.
    pub const DISCARDS: &'static str = "rack:discarded";

    pub fn new() -> Result<GymScope, FrameFault> {
        let scope = ScopeRef::new("self/gym");
        let scope = scope.map_err(|_| FrameFault::shape("scope", "the gym's"))?;

        Ok(GymScope { scope })
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    // Whether all the person keeps in the gym is here. Until it is, nobody can say that something is not there.
    pub fn is_whole(&self, store: &mut LentStore<'_, '_>) -> Result<bool, ReadError> {
        Ok(store.is_whole(&self.scope)?)
    }

    // Every record of one type that the view shows, each read by its id.
    pub fn read_all<T>(
        &self,
        store: &mut LentStore<'_, '_>,
        kind: ViewKind,
        type_name: &'static str,
        read: fn(&str, &StoredRecord<'_>) -> Result<T, Unreadable>,
    ) -> Result<Vec<T>, ReadError> {
        Ok(self.of_types(store, kind, &[type_name])?.records(type_name, read)?)
    }

    fn of_types(
        &self,
        store: &mut LentStore<'_, '_>,
        kind: ViewKind,
        type_names: &[&'static str],
    ) -> Result<GymView, ReadError> {
        let mut views = BTreeMap::new();
        for type_name in type_names {
            let of_type = ScopeType::new(store.registry(), self.scope.clone(), type_name)?;
            let view = store.read(&ViewQuery::new(ScopePart::OneType(of_type), kind))?;
            views.insert(*type_name, Arc::new(view));
        }

        Ok(GymView::Types(views))
    }
}

// What one reading of the gym showed: every record of it, or those of some types alone. It is asked only of what it read, so no type that was left out is ever told as one without a record.
#[derive(Clone, Debug)]
pub enum GymView {
    Whole(Arc<View>),
    Types(BTreeMap<&'static str, Arc<View>>),
}

impl GymView {
    pub fn new(view: Arc<View>) -> GymView {
        GymView::Whole(view)
    }

    pub fn drawn(store: &mut LentStore<'_, '_>) -> Result<GymView, ReadError> {
        let gym = GymScope::new()?;

        Ok(GymView::Whole(store.drawn(ScopePart::Whole(gym.scope))?))
    }

    // Some types alone, as they are drawn.
    pub fn drawn_types(
        store: &mut LentStore<'_, '_>,
        type_names: &[&'static str],
    ) -> Result<GymView, ReadError> {
        GymScope::new()?.of_types(store, ViewKind::Drawn, type_names)
    }

    // The sets of one workout, as they are drawn, found by the workout they name.
    pub fn drawn_sets(
        store: &mut LentStore<'_, '_>,
        workout: &WorkoutId,
    ) -> Result<Vec<NotedSet>, ReadError> {
        let gym = GymScope::new()?;
        let sets = ScopeType::new(store.registry(), gym.scope, GymScope::SET)?;
        let workout = RecordId::named(workout.as_str());
        let of_workout = ReferringQuery::new(sets, "sessionId", workout, ViewKind::Drawn)?;
        let view = GymView::new(Arc::new(store.read(&of_workout)?));

        Ok(view.records(GymScope::SET, StoredRecord::noted_set)?)
    }

    pub fn stored(store: &mut LentStore<'_, '_>) -> Result<GymView, ReadError> {
        let gym = GymScope::new()?;
        let stored = ViewQuery::new(ScopePart::Whole(gym.scope), ViewKind::Stored);

        Ok(GymView::new(Arc::new(store.read(&stored)?)))
    }

    fn of_type(&self, type_name: &str) -> &View {
        match self {
            GymView::Whole(view) => view,
            GymView::Types(views) => match views.get(type_name) {
                Some(view) => view,
                None => unreachable!("a view is asked only of the types it read"),
            },
        }
    }

    // The sets of one workout. Each set is asked which workout it belongs to and only these are read whole, so one that nobody can read stops only what asks after its own workout.
    pub fn sets(&self, workout: &WorkoutId) -> Result<Vec<NotedSet>, Unreadable> {
        let mut own = Vec::new();
        for shown in self.of_type(GymScope::SET).records() {
            let is_set = shown.name().type_name() == GymScope::SET && shown.is_visible();
            let Some(record) = shown.record().filter(|_| is_set) else {
                continue;
            };
            let stored = StoredRecord::new(GymScope::SET, record);
            if stored.value("sessionId").and_then(Json::as_str) != Some(workout.as_str()) {
                continue;
            }

            let id = shown.name().id().text();
            let id = id.ok_or(Unreadable::new(GymScope::SET, "id"))?;
            own.push(StoredRecord::noted_set(&id, &stored)?);
        }
        Ok(own)
    }

    // What stands under an id: one that was deleted is dead for good, and never one nobody had.
    pub fn named<T>(
        &self,
        type_name: &'static str,
        id: &str,
        read: fn(&str, &StoredRecord<'_>) -> Result<T, Unreadable>,
    ) -> Result<Named<T>, Unreadable> {
        let name = RecordName::new(type_name, RecordId::named(id));

        match self.of_type(type_name).record(&name) {
            Some(record) if record.is_visible() => {
                read(id, &StoredRecord::new(type_name, record)).map(Named::Alive)
            }
            Some(_) => Ok(Named::Dead),
            None => Ok(Named::Unknown),
        }
    }

    pub fn record(&self, type_name: &str, id: &str) -> Option<&Record> {
        self.of_type(type_name).record(&RecordName::new(type_name, RecordId::named(id)))
    }

    // The names of every record of one type, one that is gone among them.
    pub fn names(&self, type_name: &str) -> BTreeSet<RecordName> {
        let names = self.of_type(type_name).records().iter().map(|record| record.name());
        let names = names.filter(|name| name.type_name() == type_name);

        names.cloned().collect()
    }

    // How many of one type it shows.
    pub fn count(&self, type_name: &str) -> usize {
        let shown = self.of_type(type_name).records().iter().filter(|shown| shown.is_visible());

        shown.filter(|shown| shown.name().type_name() == type_name).count()
    }

    pub fn shows_any(&self, type_names: &[&str]) -> bool {
        type_names.iter().any(|type_name| {
            let mut shown = self.of_type(type_name).records().iter();
            shown.any(|shown| shown.is_visible() && shown.name().type_name() == *type_name)
        })
    }

    // Those of one type, each read by its id.
    pub fn records<T>(
        &self,
        type_name: &'static str,
        read: fn(&str, &StoredRecord<'_>) -> Result<T, Unreadable>,
    ) -> Result<Vec<T>, Unreadable> {
        let shown = self.of_type(type_name).records().iter().filter(|shown| shown.is_visible());
        let of_type = shown.filter(|shown| shown.name().type_name() == type_name);

        let values = of_type.map(|shown| {
            let (Some(id), Some(record)) = (shown.name().id().text(), shown.record()) else {
                return Err(Unreadable::new(type_name, "id"));
            };
            read(&id, &StoredRecord::new(type_name, record))
        });
        values.collect()
    }
}

// The gym as one turn holds it: as it is drawn, and as it stands without what may still be undone. The engine keeps what is drawn between its turns, so asked for again it costs what moved since; what stands beneath a deletion is read whole.
#[derive(Debug)]
pub struct HeldGym {
    drawn: GymView,
    // None while nothing can be undone, for then the two are the same.
    stored: Option<GymView>,
}

impl HeldGym {
    pub fn new(drawn: GymView, stored: Option<GymView>) -> HeldGym {
        HeldGym { drawn, stored }
    }

    pub fn read(store: &mut LentStore<'_, '_>) -> Result<HeldGym, ReadError> {
        let gym = GymScope::new()?;
        let undoable = store.read(&UndoOffersQuery::new(gym.scope))?;
        let stored = match undoable.offers().is_empty() {
            true => None,
            false => Some(GymView::stored(store)?),
        };

        Ok(HeldGym {
            drawn: GymView::drawn(store)?,
            stored,
        })
    }

    pub fn drawn(&self) -> &GymView {
        &self.drawn
    }

    // The gym without what may still be undone, none while nothing can be.
    pub fn undone(&self) -> Option<&GymView> {
        self.stored.as_ref()
    }

    pub fn stored(&self) -> &GymView {
        self.stored.as_ref().unwrap_or(&self.drawn)
    }
}

// A record of the gym's as the store holds it, read into the gym's own values.
pub struct StoredRecord<'r> {
    type_name: &'static str,
    record: &'r Record,
}

impl<'r> StoredRecord<'r> {
    pub fn new(type_name: &'static str, record: &'r Record) -> StoredRecord<'r> {
        StoredRecord { type_name, record }
    }

    pub fn routine(id: &str, stored: &StoredRecord<'_>) -> Result<Routine, Unreadable> {
        let id = RoutineId::new(id).map_err(|_| stored.unreadable("id"))?;
        let name = stored.required("name", stored.name("name")?)?;
        let lines = stored.value("entries").and_then(PlanLines::read);
        let lines = stored.required("entries", lines)?;
        let position = match stored.value("position") {
            Some(position) => {
                let position = position.as_number().and_then(Number::safe_count);
                let position = position.and_then(|position| u32::try_from(position).ok());
                stored.required("position", position)?
            }
            None => 0,
        };

        let routine = Routine::new(id, name, lines).with_position(position);
        Ok(match stored.revision("revision")? {
            Some(revision) => routine.with_revision(revision),
            None => routine,
        })
    }

    pub fn workout(id: &str, stored: &StoredRecord<'_>) -> Result<StoredWorkout, Unreadable> {
        let id = WorkoutId::new(id).map_err(|_| stored.unreadable("id"))?;
        let started_at = stored.required("startedAt", stored.instant("startedAt")?)?;
        let routine = stored.routine_id("routineId")?;
        let history_routine = stored.routine_id("historyRoutineId")?;
        let display_name = stored.word("displayName")?.map(str::to_owned);

        let workout = Workout::new(id, started_at)
            .with_routine(routine, history_routine)
            .with_display_name(display_name);
        let workout = match stored.instant("finishedAt")? {
            Some(at) => workout.with_finish(Finish::new(at, stored.closed_by()?)),
            None => workout,
        };
        let workout = match stored.revision("planRevision")? {
            Some(revision) => workout.with_plan_revision(revision),
            None => workout,
        };

        let started_from = stored.revision("routineRevision")?;
        Ok(match stored.value("plan").map(PlanLines::plan) {
            Some(Some(plan)) => StoredWorkout::new(workout.with_plan(plan), started_from),
            Some(None) => {
                StoredWorkout::new(workout, started_from).with_plan_fault(stored.unreadable("plan"))
            }
            None => StoredWorkout::new(workout, started_from),
        })
    }

    pub fn noted_set(id: &str, stored: &StoredRecord<'_>) -> Result<NotedSet, Unreadable> {
        let workout = stored.word("sessionId")?.and_then(|id| WorkoutId::new(id).ok());
        let movement = stored.word("exerciseId")?.and_then(|id| MovementId::new(id).ok());
        let load = stored.value("weightKg").and_then(Json::as_number);
        let load = load.and_then(|load| HeldLoad::new(load.get()).ok());
        let reps = stored.value("reps").and_then(Json::as_number);
        let reps = reps.and_then(Number::safe_integer).and_then(|reps| Reps::new(reps).ok());

        let set = LoggedSet::new(
            SetId::new(id).map_err(|_| stored.unreadable("id"))?,
            stored.required("sessionId", workout)?,
            stored.required("exerciseId", movement)?,
            stored.required("weightKg", load)?,
            stored.required("reps", reps)?,
            stored.required("completedAt", stored.instant("completedAt")?)?,
        );
        let set = match stored.set_number()? {
            Some(number) => set.with_number(number),
            None => set,
        };
        Ok(NotedSet::new(
            set,
            stored.word("note")?.unwrap_or_default().to_owned(),
        ))
    }

    // None where its key is no day of the calendar, for then it stands on none.
    pub fn weigh_in(id: &str, stored: &StoredRecord<'_>) -> Result<Option<WeighIn>, Unreadable> {
        let kg = stored.value("kg").and_then(Json::as_number);
        let weight = kg.and_then(|kg| BodyWeight::new(kg.get()).ok());
        let weight = stored.required("kg", weight)?;
        let recorded_at = stored.required("recordedAt", stored.instant("recordedAt")?)?;

        let day = Day::entered(id).ok();
        Ok(day.map(|day| WeighIn::new(day, weight, recorded_at)))
    }

    pub fn rest(_: &str, stored: &StoredRecord<'_>) -> Result<RestPreference, Unreadable> {
        let rest = match stored.value("restSeconds") {
            Some(rest) => {
                let rest = rest.as_number().and_then(Number::safe_integer);
                let rest = rest.and_then(|rest| RestSeconds::new(rest).ok());
                Some(stored.required("restSeconds", rest)?)
            }
            None => None,
        };
        let has_sound = match stored.value("restSound") {
            Some(sound) => stored.required("restSound", sound.as_bool())?,
            None => RestPreference::default().has_sound(),
        };

        Ok(RestPreference::new(rest, has_sound))
    }

    pub fn own_movement(id: &str, stored: &StoredRecord<'_>) -> Result<OwnMovement, Unreadable> {
        let step = stored.value("stepKg").and_then(Json::as_number);
        let step = step.and_then(|step| Step::new(step.get()).ok());

        Ok(OwnMovement::new(
            MovementId::new(id).map_err(|_| stored.unreadable("id"))?,
            stored.required("name", stored.name("name")?)?,
            stored.required("pattern", stored.pattern()?)?,
            stored.required("equipment", stored.equipment()?)?,
            stored.required("stepKg", step)?,
            stored.aliases()?,
        ))
    }

    pub fn movement_override(
        id: &str,
        stored: &StoredRecord<'_>,
    ) -> Result<MovementOverride, Unreadable> {
        let load_count = match stored.value("loadCount") {
            Some(count) => {
                let count = count.as_number().and_then(Number::safe_integer);
                let count = count.and_then(|count| LoadCount::new(count).ok());
                Some(stored.required("loadCount", count)?)
            }
            None => None,
        };

        Ok(MovementOverride::new(
            MovementId::new(id).map_err(|_| stored.unreadable("id"))?,
            stored.name("name")?,
            stored.equipment()?,
            load_count,
            stored.aliases()?,
        ))
    }

    pub fn note(id: &str, stored: &StoredRecord<'_>) -> Result<Note, Unreadable> {
        let body = stored.word("body")?.unwrap_or_default().to_owned();
        let order = stored.word("ord")?.unwrap_or_default().to_owned();

        let id = NoteId::new(id).map_err(|_| stored.unreadable("id"))?;
        let title = stored.required("title", stored.name("title")?)?;
        Ok(Note::new(id, title, body, order))
    }

    pub fn routine_proposal(
        id: &str,
        stored: &StoredRecord<'_>,
    ) -> Result<RoutineProposal, Unreadable> {
        let intent = stored.word("intent")?;
        let intent = RoutineIntent::all().into_iter().find(|known| Some(known.name()) == intent);

        let proposed = RoutineProposal::new(
            stored.required("routineId", stored.routine_id("routineId")?)?,
            stored.required("intent", intent)?,
            stored.required("proposedName", stored.name("proposedName")?)?,
            stored.proposal(id, RoutineProposalId::new)?,
        );
        Ok(match stored.name("baseName")? {
            Some(base_name) => proposed.with_base_name(base_name),
            None => proposed,
        })
    }

    pub fn workout_proposal(
        id: &str,
        stored: &StoredRecord<'_>,
    ) -> Result<WorkoutProposal, Unreadable> {
        let workout = stored.word("sessionId")?.and_then(|id| WorkoutId::new(id).ok());

        Ok(WorkoutProposal::new(
            stored.required("sessionId", workout)?,
            stored.proposal(id, WorkoutProposalId::new)?,
        ))
    }

    pub fn thread(id: &str, stored: &StoredRecord<'_>) -> Result<Thread, Unreadable> {
        let id = ThreadId::new(id).map_err(|_| stored.unreadable("id"))?;
        let title = stored.word("title")?.unwrap_or_default().to_owned();

        Ok(Thread::new(id, title))
    }

    // One whose calls or receipt nobody can read is shown all the same, and says so.
    pub fn message(id: &str, stored: &StoredRecord<'_>) -> Result<CoachMessage, Unreadable> {
        let thread = stored.word("threadId")?.and_then(|id| ThreadId::new(id).ok());
        let role = stored.word("role")?;
        let role = Role::all().into_iter().find(|known| Some(known.name()) == role);
        let state = match stored.word("state")? {
            Some(state) => {
                let state = MessageState::all().into_iter().find(|known| known.name() == state);
                stored.required("state", state)?
            }
            None => MessageState::Running,
        };

        let message = Message::new(
            MessageId::new(id).map_err(|_| stored.unreadable("id"))?,
            stored.required("threadId", thread)?,
            stored.required("role", role)?,
            stored.required("at", stored.instant("at")?)?,
        )
        .with_state(state)
        .with_text(stored.word("text")?.unwrap_or_default().to_owned());
        let message = match stored.word("replica")? {
            Some(replica) => message.with_replica(replica.to_owned()),
            None => message,
        };
        let message = match stored.value("calls") {
            Some(calls) => message.with_calls(Held::new(
                CallRegister::calls(calls).ok_or(StoredRecord::off_shape("calls")),
            )),
            None => message,
        };
        let message = match stored.value("receipt") {
            Some(receipt) => message.with_receipt(Held::new(
                CallRegister::receipt(receipt).ok_or(StoredRecord::off_shape("receipt")),
            )),
            None => message,
        };

        let is_truncated = stored.value("truncated").and_then(Json::as_bool).unwrap_or(false);
        let pictures = stored.value("pictures").map(SentPicture::listed).unwrap_or_default();
        Ok(CoachMessage::new(message, is_truncated, pictures))
    }

    // Where and when a message was said, for a list that reads no word of it.
    pub fn said(id: &str, stored: &StoredRecord<'_>) -> Result<Said, Unreadable> {
        let thread = stored.word("threadId")?.and_then(|id| ThreadId::new(id).ok());

        Ok(Said::new(
            MessageId::new(id).map_err(|_| stored.unreadable("id"))?,
            stored.required("threadId", thread)?,
            stored.required("at", stored.instant("at")?)?,
        ))
    }

    // The id of an answer that is still being written, as far as is known here. None of any other message, one this build cannot read among them.
    pub fn running_answer(
        id: &str,
        stored: &StoredRecord<'_>,
    ) -> Result<Option<MessageId>, Unreadable> {
        let is_answer = stored.word("role") == Ok(Some(Role::Coach.name()));
        let is_running = stored
            .word("state")
            .is_ok_and(|state| state.is_none_or(|state| state == MessageState::Running.name()));

        Ok(MessageId::new(id).ok().filter(|_| is_answer && is_running))
    }

    fn off_shape(member: &str) -> ShapeError {
        ShapeError::Member {
            path: member.to_owned(),
        }
    }

    // None until the account has written it. It is told again as it stands.
    pub fn routine_creation(
        _: &str,
        stored: &StoredRecord<'_>,
    ) -> Result<Option<Json>, Unreadable> {
        Ok(stored.value("snapshot").cloned())
    }

    // What a proposal is whatever it is over.
    fn proposal<I: Clone + PartialEq>(
        &self,
        id: &str,
        new_id: fn(&str) -> Result<I, IdError>,
    ) -> Result<Proposal<I>, Unreadable> {
        let id = new_id(id).map_err(|_| self.unreadable("id"))?;
        let changes = self.value("changes").and_then(DiffLines::read);
        let summary = self.word("summary")?.unwrap_or_default().to_owned();
        let proposal = Proposal::new(id, self.required("changes", changes)?, self.source()?)
            .with_summary(summary)
            .with_state(self.proposal_state(new_id)?);

        let proposal = match self.revision("baseRevision")? {
            Some(revision) => proposal.with_base_revision(revision),
            None => proposal,
        };
        let proposal = match self.value("changeCount") {
            Some(count) => {
                let count = count.as_number().and_then(Number::safe_count);
                let count = count.and_then(|count| u32::try_from(count).ok());
                proposal.with_change_count(self.required("changeCount", count)?)
            }
            None => proposal,
        };
        Ok(match self.instant("settledAt")? {
            Some(settled_at) => proposal.with_settled_at(settled_at),
            None => proposal,
        })
    }

    fn source(&self) -> Result<ProposalSource, Unreadable> {
        let door = self.word("door")?;
        let door = Door::all().into_iter().find(|known| Some(known.name()) == door);
        let thread = match self.word("threadId")? {
            Some(thread) => Some(self.required("threadId", ThreadId::new(thread).ok())?),
            None => None,
        };

        Ok(ProposalSource::new(
            self.required("door", door)?,
            self.word("connection")?.map(str::to_owned),
            self.word("agent")?.map(str::to_owned),
            thread,
        ))
    }

    fn proposal_state<I>(
        &self,
        new_id: fn(&str) -> Result<I, IdError>,
    ) -> Result<ProposalState<I>, Unreadable> {
        let by = match self.word("supersededBy")? {
            Some(by) => Some(self.required("supersededBy", new_id(by).ok())?),
            None => None,
        };

        match self.word("state")? {
            None | Some("pending") => Ok(ProposalState::Pending),
            Some("applied") => Ok(ProposalState::Applied),
            Some("dismissed") => Ok(ProposalState::Dismissed),
            Some("superseded") => Ok(ProposalState::Superseded { by }),
            Some(_) => Err(self.unreadable("state")),
        }
    }

    fn instant(&self, field: &'static str) -> Result<Option<EpochMillis>, Unreadable> {
        let Some(value) = self.value(field) else {
            return Ok(None);
        };

        let millis = value.as_number().and_then(Number::safe_count);
        self.required(field, millis.map(EpochMillis::new)).map(Some)
    }

    fn revision(&self, field: &'static str) -> Result<Option<Revision>, Unreadable> {
        let Some(value) = self.value(field) else {
            return Ok(None);
        };

        let revision = value.as_number().and_then(Number::safe_integer);
        let revision = revision.and_then(|revision| Revision::new(revision).ok());
        self.required(field, revision).map(Some)
    }

    fn routine_id(&self, field: &'static str) -> Result<Option<RoutineId>, Unreadable> {
        let Some(id) = self.word(field)? else {
            return Ok(None);
        };

        self.required(field, RoutineId::new(id).ok()).map(Some)
    }

    fn closed_by(&self) -> Result<Option<ClosedBy>, Unreadable> {
        let Some(word) = self.word("closedBy")? else {
            return Ok(None);
        };

        let closed_by = ClosedBy::all().into_iter().find(|closed_by| closed_by.name() == word);
        self.required("closedBy", closed_by).map(Some)
    }

    // None until the account has numbered it.
    fn set_number(&self) -> Result<Option<SetNumber>, Unreadable> {
        let declared = self.record.type_decl().field("setNumber");
        let Some(serial) = declared.and_then(|declared| self.record.serial(declared)) else {
            return Ok(None);
        };

        let number = i64::try_from(serial.get()).ok();
        let number = number.and_then(|number| SetNumber::new(number).ok());
        self.required("setNumber", number).map(Some)
    }

    fn name(&self, field: &'static str) -> Result<Option<Name>, Unreadable> {
        Ok(self.word(field)?.map(Name::new))
    }

    fn pattern(&self) -> Result<Option<Pattern>, Unreadable> {
        let Some(word) = self.word("pattern")? else {
            return Ok(None);
        };

        let pattern = Pattern::all().into_iter().find(|pattern| pattern.name() == word);
        self.required("pattern", pattern).map(Some)
    }

    fn equipment(&self) -> Result<Option<Equipment>, Unreadable> {
        let Some(word) = self.word("equipment")? else {
            return Ok(None);
        };

        let equipment = Equipment::all().into_iter().find(|equipment| equipment.name() == word);
        self.required("equipment", equipment).map(Some)
    }

    fn aliases(&self) -> Result<Aliases, Unreadable> {
        match self.value("aliases") {
            Some(aliases) => self.required("aliases", AliasList::read(aliases)),
            None => Ok(Aliases::default()),
        }
    }

    fn word(&self, field: &'static str) -> Result<Option<&'r str>, Unreadable> {
        match self.value(field) {
            Some(value) => self.required(field, value.as_str()).map(Some),
            None => Ok(None),
        }
    }

    fn required<T>(&self, field: &'static str, value: Option<T>) -> Result<T, Unreadable> {
        value.ok_or(self.unreadable(field))
    }

    fn unreadable(&self, field: &'static str) -> Unreadable {
        Unreadable::new(self.type_name, field)
    }

    // None where the field was never written, or was written away.
    fn value(&self, field: &str) -> Option<&'r Json> {
        let declared = self.record.type_decl().field(field)?;
        let register = self.record.lattices().register(declared)?;

        Some(register.value()).filter(|value| **value != Json::Null)
    }
}

// The names a movement went by, as a record and the phone's own row hold them.
pub struct AliasList;

impl AliasList {
    pub fn read(names: &Json) -> Option<Aliases> {
        let names = names.as_array()?.iter().map(|name| name.as_str().map(Name::new));

        Some(Aliases::new(names.collect::<Option<Vec<Name>>>()?))
    }

    pub fn written(aliases: &Aliases) -> Json {
        let names = aliases.names().iter().map(|name| Json::String(name.as_str().into()));

        Json::Array(names.collect())
    }
}

// A load or a step, as a record holds it. The write rounds it to the cents its field is kept in.
pub struct Kilograms;

impl Kilograms {
    pub fn written(kg: f64) -> Json {
        let Ok(kg) = Number::new(kg) else {
            unreachable!("a load and a step are finite by their own types");
        };

        Json::Number(kg)
    }
}

// An instant, as a record and a command hold it.
pub struct Instant;

impl Instant {
    pub fn written(at: EpochMillis) -> Json {
        Json::Number(Number::count(at.millis()))
    }
}

// The lines of a routine and the plan of a workout, as their records hold them.
pub struct PlanLines;

impl PlanLines {
    pub fn plan(plan: &Json) -> Option<Plan> {
        let routine_name = plan.get("routine")?.as_str()?.to_owned();

        Some(Plan::new(
            routine_name,
            PlanLines::read(plan.get("entries")?)?,
        ))
    }

    pub fn written_plan(plan: &Plan) -> Json {
        ObjectBuilder::new()
            .str("routine", plan.routine_name())
            .json("entries", PlanLines::written(plan.entries()))
            .object()
    }

    pub fn read(lines: &Json) -> Option<Vec<PlanEntry>> {
        lines.as_array()?.iter().map(PlanLines::line).collect()
    }

    pub fn written(lines: &[PlanEntry]) -> Json {
        let lines = lines.iter().map(|line| {
            let entry = ObjectBuilder::new().str("exerciseId", line.movement().as_str());
            PlanLines::with_targets(entry, line.targets()).object()
        });

        Json::Array(lines.collect())
    }

    // What a line asks for, written into it.
    pub fn with_targets(line: ObjectBuilder, targets: &Targets) -> ObjectBuilder {
        let line = match targets.sets() {
            Some(sets) => {
                let sets = sets.iter().map(PlanLines::written_set).collect();
                line.json("sets", Json::Array(sets))
            }
            None => line,
        };

        match targets.rest() {
            Some(rest) => line.count("restSeconds", u64::from(rest.count())),
            None => line,
        }
    }

    fn line(line: &Json) -> Option<PlanEntry> {
        let movement = MovementId::new(line.get("exerciseId")?.as_str()?).ok()?;

        Some(PlanEntry::new(movement, PlanLines::targets(line)?))
    }

    pub fn targets(line: &Json) -> Option<Targets> {
        let sets = match line.get("sets") {
            Some(sets) => Some(PlanLines::sets(sets)?),
            None => None,
        };
        let rest = match line.get("restSeconds") {
            Some(rest) => Some(RestSeconds::new(rest.as_number()?.safe_integer()?).ok()?),
            None => None,
        };

        Some(Targets::new(sets, rest))
    }

    pub fn sets(sets: &Json) -> Option<Vec<SetTarget>> {
        sets.as_array()?.iter().map(PlanLines::set).collect()
    }

    fn set(set: &Json) -> Option<SetTarget> {
        let members = set.as_object()?;
        let reps = match members.get("reps") {
            Some(reps) => Some(TargetReps::new(reps.as_number()?.safe_integer()?).ok()?),
            None => None,
        };
        let load = match members.get("weightKg") {
            Some(load) => Some(HeldLoad::new(load.as_number()?.get()).ok()?),
            None => None,
        };

        Some(SetTarget::new(reps, load))
    }

    fn written_set(target: &SetTarget) -> Json {
        let mut set = ObjectBuilder::new();
        if let Some(reps) = target.reps() {
            set = set.count("reps", u64::from(reps.count()));
        }
        if let Some(load) = target.load() {
            set = set.json("weightKg", Kilograms::written(load.kg()));
        }

        set.object()
    }
}

// What a proposal would change, as its record holds it: every line it keeps, adds, sets otherwise or takes away.
pub struct DiffLines;

impl DiffLines {
    pub fn read(lines: &Json) -> Option<Diff> {
        let lines = lines.as_array()?.iter().map(DiffLines::line);

        Some(Diff::held(lines.collect::<Option<Vec<DiffLine>>>()?))
    }

    pub fn written(changes: &Diff) -> Json {
        let lines = changes.lines().iter().map(|line| DiffLines::written_line(line).object());

        Json::Array(lines.collect())
    }

    pub fn written_line(line: &DiffLine) -> ObjectBuilder {
        let written = ObjectBuilder::new()
            .str("kind", line.change().name())
            .str("exerciseId", line.movement().as_str());

        let sides = [("before", line.before()), ("after", line.after())];
        sides.into_iter().fold(written, |written, (side, targets)| match targets {
            Some(targets) => {
                let targets = PlanLines::with_targets(ObjectBuilder::new(), targets);
                written.json(side, targets.object())
            }
            None => written,
        })
    }

    fn line(line: &Json) -> Option<DiffLine> {
        let kind = line.get("kind")?.as_str()?;
        let side = |side: &str| match line.get(side) {
            Some(targets) => PlanLines::targets(targets).map(Some),
            None => Some(None),
        };

        Some(DiffLine::new(
            LineChange::all().into_iter().find(|known| known.name() == kind)?,
            MovementId::new(line.get("exerciseId")?.as_str()?).ok()?,
            side("before")?,
            side("after")?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cases::{Case, CaseFile};

    // Any other message would be looked at again each minute, and for nothing.
    #[test]
    fn only_an_answer_that_still_runs_may_have_been_left_by_its_phone() {
        let said = |id: &str, fields: &str| {
            format!(
                r#"{{"t":"message","id":"{id}","seq":1,"born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{{{fields}}}}}"#
            )
        };
        let role = |role: &str| format!(r#""role":["{role}","1000:0:r_aaaaaaaaaaaa"]"#);
        let answer = |state: &str| {
            let of_coach = role("coach");
            format!(r#"{of_coach},"state":["{state}","1000:0:r_aaaaaaaaaaaa"]"#)
        };
        let rows = [
            said("question0001", &role("person")),
            said("begun0000001", &role("coach")),
            said("running00001", &answer("running")),
            said("completed001", &answer("completed")),
            said("interrupted1", &answer("interrupted")),
        ];

        let rows = Json::parse(format!("[{}]", rows.join(",")).as_bytes()).unwrap();
        let file = CaseFile::new("[]");
        let gym = Case::view(file.registry(), rows.as_array().unwrap());
        let answers = gym.records(GymScope::MESSAGE, StoredRecord::running_answer).unwrap();

        let running: Vec<&str> = answers.iter().flatten().map(MessageId::as_str).collect();
        assert_eq!(running, ["begun0000001", "running00001"]);
    }
}
