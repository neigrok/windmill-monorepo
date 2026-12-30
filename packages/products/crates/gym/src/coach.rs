use std::cmp::Ordering;
use std::ops::RangeInclusive;

use crate::errors::ShapeError;
use crate::ids::{IdText, MessageId, SetId, ThreadId, WorkoutId};
use crate::time::EpochMillis;
use crate::values::Words;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    id: ThreadId,
    title: Words,
}

impl Thread {
    pub fn new(id: ThreadId, title: String) -> Thread {
        Thread {
            id,
            title: Words::new(title),
        }
    }

    pub fn id(&self) -> &ThreadId {
        &self.id
    }

    pub fn title(&self) -> &str {
        self.title.as_str()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Lifter,
    Coach,
}

impl Role {
    pub fn all() -> [Role; 2] {
        [Role::Lifter, Role::Coach]
    }

    pub fn name(self) -> &'static str {
        match self {
            Role::Lifter => "lifter",
            Role::Coach => "coach",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageState {
    Running,
    Interrupted,
    Completed,
    Declined,
    Failed,
    Stopped,
}

impl MessageState {
    pub fn all() -> [MessageState; 6] {
        [
            MessageState::Running,
            MessageState::Interrupted,
            MessageState::Completed,
            MessageState::Declined,
            MessageState::Failed,
            MessageState::Stopped,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            MessageState::Running => "running",
            MessageState::Interrupted => "interrupted",
            MessageState::Completed => "completed",
            MessageState::Declined => "declined",
            MessageState::Failed => "failed",
            MessageState::Stopped => "stopped",
        }
    }

    // An interrupted turn is another device's guess, which the writer may still go past; the rest are its own word.
    pub fn is_final(self) -> bool {
        match self {
            MessageState::Running | MessageState::Interrupted => false,
            MessageState::Completed
            | MessageState::Declined
            | MessageState::Failed
            | MessageState::Stopped => true,
        }
    }

    // Whether the next question tells the model of a turn that stands so. A declined one it does not: the provider usually declines a conversation that still holds it.
    pub fn is_remembered(self) -> bool {
        match self {
            MessageState::Completed
            | MessageState::Failed
            | MessageState::Stopped
            | MessageState::Interrupted => true,
            MessageState::Running | MessageState::Declined => false,
        }
    }
}

// A register an intent writes on a message, with what it sent where the rule reads that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessageRegister {
    Replica,
    State,
    Truncated,
    Text,
    Calls(Held<Vec<Call>>),
    Receipt(Held<TurnReceipt>),
}

impl MessageRegister {
    pub fn name(&self) -> &'static str {
        match self {
            MessageRegister::Replica => "replica",
            MessageRegister::State => "state",
            MessageRegister::Truncated => "truncated",
            MessageRegister::Text => "text",
            MessageRegister::Calls(_) => "calls",
            MessageRegister::Receipt(_) => "receipt",
        }
    }

    pub fn is_coach_s(&self) -> bool {
        match self {
            MessageRegister::Replica
            | MessageRegister::State
            | MessageRegister::Truncated
            | MessageRegister::Calls(_)
            | MessageRegister::Receipt(_) => true,
            MessageRegister::Text => false,
        }
    }

    // Whether it stands as the writer left it once the turn is over. That the answer was cut may still be noted.
    pub fn is_final_with_the_turn(&self) -> bool {
        match self {
            MessageRegister::State
            | MessageRegister::Text
            | MessageRegister::Calls(_)
            | MessageRegister::Receipt(_) => true,
            MessageRegister::Replica | MessageRegister::Truncated => false,
        }
    }

    pub fn refuse_off_shape(&self) -> Result<(), ShapeError> {
        match self {
            MessageRegister::Calls(calls) => calls.entered().map(|_| ()),
            MessageRegister::Receipt(receipt) => receipt.entered().map(|_| ()),
            MessageRegister::Replica
            | MessageRegister::State
            | MessageRegister::Truncated
            | MessageRegister::Text => Ok(()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    id: MessageId,
    thread: ThreadId,
    role: Role,
    at: EpochMillis,
    replica: Option<String>,
    state: MessageState,
    text: Words,
    calls: Option<Held<Vec<Call>>>,
    receipt: Option<Held<TurnReceipt>>,
}

impl Message {
    // What a lifter's own message may say; a Coach answer is bounded by its register alone.
    pub const MAX_QUESTION_BYTES: usize = 8_000;

    pub fn new(id: MessageId, thread: ThreadId, role: Role, at: EpochMillis) -> Message {
        Message {
            id,
            thread,
            role,
            at,
            replica: None,
            state: MessageState::Running,
            text: Words::default(),
            calls: None,
            receipt: None,
        }
    }

    // The order in which a conversation was said. A question and its answer begin at one moment, and the question was said first.
    pub fn compare_said(&self, other: &Message) -> Ordering {
        let place = |message: &Message| (message.at, message.role == Role::Coach);

        place(self).cmp(&place(other)).then_with(|| self.id.cmp(&other.id))
    }

    pub fn id(&self) -> &MessageId {
        &self.id
    }

    pub fn thread(&self) -> &ThreadId {
        &self.thread
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }

    // The device whose Coach writes the answer.
    pub fn replica(&self) -> Option<&str> {
        self.replica.as_deref()
    }

    pub fn state(&self) -> MessageState {
        self.state
    }

    pub fn text(&self) -> &str {
        self.text.as_str()
    }

    pub fn calls(&self) -> Option<&Held<Vec<Call>>> {
        self.calls.as_ref()
    }

    pub fn receipt(&self) -> Option<&Held<TurnReceipt>> {
        self.receipt.as_ref()
    }

    pub fn with_replica(self, replica: String) -> Message {
        Message {
            replica: Some(replica),
            ..self
        }
    }

    pub fn with_state(self, state: MessageState) -> Message {
        Message { state, ..self }
    }

    pub fn with_text(self, text: String) -> Message {
        Message {
            text: Words::new(text),
            ..self
        }
    }

    pub fn with_calls(self, calls: Held<Vec<Call>>) -> Message {
        Message {
            calls: Some(calls),
            ..self
        }
    }

    pub fn with_receipt(self, receipt: Held<TurnReceipt>) -> Message {
        Message {
            receipt: Some(receipt),
            ..self
        }
    }
}

// What a message's calls or receipt read as. An old one off today's shape is held; a write of one is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held<T> {
    Shaped(T),
    OffShape(ShapeError),
}

impl<T> Held<T> {
    pub fn new(read: Result<T, ShapeError>) -> Held<T> {
        match read {
            Ok(value) => Held::Shaped(value),
            Err(error) => Held::OffShape(error),
        }
    }

    pub fn entered(&self) -> Result<&T, ShapeError> {
        match self {
            Held::Shaped(value) => Ok(value),
            Held::OffShape(error) => Err(error.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallOutcome {
    Ok,
    NotOffered,
    SeatRequired,
    InvalidInput,
    InvalidArguments,
    Refused,
    LoadFloor,
    LoadBound,
    RemovesDiffer,
    ResultTooLarge,
    CoachTurnVolume,
}

impl CallOutcome {
    pub fn all() -> [CallOutcome; 11] {
        [
            CallOutcome::Ok,
            CallOutcome::NotOffered,
            CallOutcome::SeatRequired,
            CallOutcome::InvalidInput,
            CallOutcome::InvalidArguments,
            CallOutcome::Refused,
            CallOutcome::LoadFloor,
            CallOutcome::LoadBound,
            CallOutcome::RemovesDiffer,
            CallOutcome::ResultTooLarge,
            CallOutcome::CoachTurnVolume,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            CallOutcome::Ok => "ok",
            CallOutcome::NotOffered => "not-offered",
            CallOutcome::SeatRequired => "seat-required",
            CallOutcome::InvalidInput => "invalid-input",
            CallOutcome::InvalidArguments => "invalid-arguments",
            CallOutcome::Refused => "refused",
            CallOutcome::LoadFloor => "load-floor",
            CallOutcome::LoadBound => "load-bound",
            CallOutcome::RemovesDiffer => "removes-differ",
            CallOutcome::ResultTooLarge => "result-too-large",
            CallOutcome::CoachTurnVolume => "coach-turn-volume",
        }
    }

    // Whether the call was let through to run. One that was not takes no number of what the turn makes.
    pub fn is_admitted(self) -> bool {
        match self {
            CallOutcome::NotOffered | CallOutcome::SeatRequired | CallOutcome::InvalidInput => {
                false
            }
            CallOutcome::Ok
            | CallOutcome::InvalidArguments
            | CallOutcome::Refused
            | CallOutcome::LoadFloor
            | CallOutcome::LoadBound
            | CallOutcome::RemovesDiffer
            | CallOutcome::ResultTooLarge
            | CallOutcome::CoachTurnVolume => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreatedKind {
    Routine,
    Movement,
    Note,
    RoutineProposal,
    WorkoutProposal,
}

impl CreatedKind {
    pub fn all() -> [CreatedKind; 5] {
        [
            CreatedKind::Routine,
            CreatedKind::Movement,
            CreatedKind::Note,
            CreatedKind::RoutineProposal,
            CreatedKind::WorkoutProposal,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            CreatedKind::Routine => "routine",
            CreatedKind::Movement => "exercise",
            CreatedKind::Note => "note",
            CreatedKind::RoutineProposal => "proposal",
            CreatedKind::WorkoutProposal => "workoutProposal",
        }
    }
}

// A record a call made, by the id the log keeps it under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Created {
    kind: CreatedKind,
    id: IdText,
}

impl Created {
    pub const ID_LENGTH: RangeInclusive<usize> = 1..=64;

    pub fn new(kind: CreatedKind, id: &str) -> Result<Created, ShapeError> {
        let id = IdText::new("created record", id, Created::ID_LENGTH).map_err(ShapeError::Id)?;
        Ok(Created { kind, id })
    }

    pub fn kind(&self) -> CreatedKind {
        self.kind
    }

    pub fn id(&self) -> &str {
        self.id.as_str()
    }
}

// How much of the log an answer read: its sets, its workouts and the weeks they fall in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    sets: u32,
    workouts: u32,
    weeks: u32,
}

impl Tally {
    pub const MAX_COUNT: i64 = 2_147_483_647;

    pub fn new(sets: u32, workouts: u32, weeks: u32) -> Tally {
        Tally {
            sets,
            workouts,
            weeks,
        }
    }

    // One a message sends, whose counts are any the wire can write.
    pub fn sent(sets: i64, workouts: i64, weeks: i64) -> Result<Tally, ShapeError> {
        Ok(Tally {
            sets: Tally::count(sets)?,
            workouts: Tally::count(workouts)?,
            weeks: Tally::count(weeks)?,
        })
    }

    pub fn plus(self, other: Tally) -> Tally {
        Tally {
            sets: self.sets.saturating_add(other.sets),
            workouts: self.workouts.saturating_add(other.workouts),
            weeks: self.weeks.saturating_add(other.weeks),
        }
    }

    fn count(sent: i64) -> Result<u32, ShapeError> {
        match u32::try_from(sent) {
            Ok(count) if sent <= Tally::MAX_COUNT => Ok(count),
            Ok(_) | Err(_) => Err(ShapeError::Count),
        }
    }

    pub fn sets(&self) -> u32 {
        self.sets
    }

    pub fn workouts(&self) -> u32 {
        self.workouts
    }

    pub fn weeks(&self) -> u32 {
        self.weeks
    }
}

// What a call read: the rows themselves, or their counts where the rows would not fit the register.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallRead {
    Served {
        workouts: Vec<WorkoutId>,
        sets: Vec<SetId>,
        weeks: Vec<WeekInstant>,
    },
    Counted(Tally),
}

// A week as a call names it, an instant JavaScript still counts exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WeekInstant(u64);

impl WeekInstant {
    pub const RANGE: RangeInclusive<u64> = 1..=9_007_199_254_740_991;

    pub fn new(millis: u64) -> Result<WeekInstant, ShapeError> {
        if !WeekInstant::RANGE.contains(&millis) {
            return Err(ShapeError::Week);
        }

        Ok(WeekInstant(millis))
    }

    pub fn millis(self) -> u64 {
        self.0
    }
}

// The round of a turn its calls ran in together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Round(IdText);

impl Round {
    pub const LENGTH: RangeInclusive<usize> = 22..=22;

    pub fn new(text: &str) -> Result<Round, ShapeError> {
        IdText::new("round", text, Round::LENGTH).map(Round).map_err(ShapeError::Id)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

// One ability Coach used while it answered. Its input is kept as the JSON it was sent as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    id: String,
    name: String,
    input: Option<Words>,
    outcome: CallOutcome,
    created: Vec<Created>,
    read: CallRead,
    round: Option<Round>,
}

impl Call {
    pub fn new(
        id: String,
        name: String,
        input: Option<String>,
        outcome: CallOutcome,
        created: Vec<Created>,
        read: CallRead,
        round: Option<Round>,
    ) -> Call {
        Call {
            id,
            name,
            input: input.map(Words::new),
            outcome,
            created,
            read,
            round,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn input(&self) -> Option<&str> {
        self.input.as_ref().map(Words::as_str)
    }

    pub fn outcome(&self) -> CallOutcome {
        self.outcome
    }

    pub fn created(&self) -> &[Created] {
        &self.created
    }

    pub fn read(&self) -> &CallRead {
        &self.read
    }

    pub fn round(&self) -> Option<&Round> {
        self.round.as_ref()
    }

    pub fn is_admitted(&self) -> bool {
        self.outcome.is_admitted()
    }

    pub fn with_read(self, read: CallRead) -> Call {
        Call { read, ..self }
    }

    pub fn without_input(self) -> Call {
        Call {
            input: None,
            ..self
        }
    }

    // With nothing of what it would have made or read.
    pub fn refused(self, outcome: CallOutcome) -> Call {
        Call {
            outcome,
            created: Vec::new(),
            read: CallRead::Served {
                workouts: Vec::new(),
                sets: Vec::new(),
                weeks: Vec::new(),
            },
            ..self
        }
    }

    // The same call run again, which made what either run made.
    pub fn after(self, earlier: Option<&Call>) -> Call {
        let mut created = earlier.map(|earlier| earlier.created.clone()).unwrap_or_default();
        for made in &self.created {
            if !created.contains(made) {
                created.push(made.clone());
            }
        }

        Call { created, ..self }
    }
}

// An answer as its message holds it, without any NUL and cut between two letters where it is past what a message takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldAnswer {
    text: Words,
    is_cut: bool,
}

impl HeldAnswer {
    pub const MAX_BYTES: usize = 131_072;

    pub fn new(answer: &str) -> HeldAnswer {
        let mut text = answer.replace('\0', "");
        let is_cut = text.len() > HeldAnswer::MAX_BYTES;
        text.truncate(text.floor_char_boundary(HeldAnswer::MAX_BYTES));

        HeldAnswer {
            text: Words::new(text),
            is_cut,
        }
    }

    pub fn text(&self) -> &str {
        self.text.as_str()
    }

    pub fn is_cut(&self) -> bool {
        self.is_cut
    }
}

// What an answer rests on: what its calls read, and what they made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnReceipt {
    read: Tally,
    results: Vec<Created>,
    is_truncated: bool,
}

impl TurnReceipt {
    pub fn new(read: Tally, results: Vec<Created>, is_truncated: bool) -> TurnReceipt {
        TurnReceipt {
            read,
            results,
            is_truncated,
        }
    }

    pub fn read(&self) -> Tally {
        self.read
    }

    pub fn results(&self) -> &[Created] {
        &self.results
    }

    // Whether the register held only some of them.
    pub fn is_truncated(&self) -> bool {
        self.is_truncated
    }
}
