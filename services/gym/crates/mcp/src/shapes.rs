use actions::read_proposal::ProposalRead;
use actions::read_workouts::WorkoutRead;
use domain::addresses::AppOrigin;
use domain::commands::log_sets::LoggedBatch;
use domain::ids::WorkoutId;
use domain::movement::Movement;
use domain::plan::{Plan, PlanEntry, SetTarget, Targets};
use domain::proposal::{DiffLine, LineChange, ProposalSource, ProposalState, RoutineProposal};
use domain::reads::estimate::Estimate;
use domain::reads::log::LogRow;
use domain::reads::program::ProgramDay;
use domain::reads::progress::{Mark, MovementFact, PerformedSet};
use domain::reads::receipt::ReadReceipt;
use domain::reads::review::{
    ComparedMovement, Comparison, PersonalRecord, RecordKind, Review, TopSet,
};
use domain::workout::{Finish, LoggedSet, LoggedWorkout, Workout};
use serde::{Serialize, Serializer};

// A number a person reads: 100 kg goes out as 100, never as 100.0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumberOut(f64);

impl NumberOut {
    pub fn new(number: f64) -> NumberOut {
        NumberOut(number)
    }
}

impl Serialize for NumberOut {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0.fract() == 0.0 {
            true => serializer.serialize_i64(self.0 as i64),
            false => serializer.serialize_f64(self.0),
        }
    }
}

// How much of the log an answer handed over, each row once. An answer that read none of it carries no tally.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TallyOut {
    sets: u32,
    sessions: u32,
    weeks: u32,
}

impl TallyOut {
    pub fn new(receipt: &ReadReceipt) -> Option<TallyOut> {
        let tally = receipt.tally();
        let is_empty = tally.sets() == 0 && tally.workouts() == 0 && tally.weeks() == 0;

        (!is_empty).then(|| TallyOut {
            sets: tally.sets(),
            sessions: tally.workouts(),
            weeks: tally.weeks(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovementOut {
    id: String,
    name: String,
    pattern: &'static str,
    equipment: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    load_count: Option<u32>,
    step_kg: NumberOut,
    custom: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    aliases: Vec<String>,
}

impl From<&Movement> for MovementOut {
    fn from(movement: &Movement) -> Self {
        let aliases = movement.aliases().names().iter();
        Self {
            id: movement.id().as_str().to_owned(),
            name: movement.name().as_str().to_owned(),
            pattern: movement.pattern().name(),
            equipment: movement.equipment().name(),
            load_count: movement.dumbbells().map(|dumbbells| dumbbells.count()),
            step_kg: NumberOut::new(movement.step().kg()),
            custom: movement.is_own(),
            aliases: aliases.map(|alias| alias.as_str().to_owned()).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetTargetOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    reps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    weight_kg: Option<NumberOut>,
}

impl From<&SetTarget> for SetTargetOut {
    fn from(target: &SetTarget) -> Self {
        Self {
            reps: target.reps().map(|reps| reps.count()),
            weight_kg: target.load().map(|load| NumberOut::new(load.kg())),
        }
    }
}

// What a line asks for: an open one says nothing.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetsOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    sets: Option<Vec<SetTargetOut>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rest_seconds: Option<u32>,
}

impl TargetsOut {
    // The sets alone, as a review shows what was planned.
    pub fn scheme(targets: &Targets) -> TargetsOut {
        TargetsOut {
            rest_seconds: None,
            ..TargetsOut::from(targets)
        }
    }
}

impl From<&Targets> for TargetsOut {
    fn from(targets: &Targets) -> Self {
        Self {
            sets: targets.sets().map(|sets| sets.iter().map(SetTargetOut::from).collect()),
            rest_seconds: targets.rest().map(|rest| rest.count()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEntryOut {
    exercise_id: String,
    #[serde(flatten)]
    targets: TargetsOut,
}

impl From<&PlanEntry> for PlanEntryOut {
    fn from(entry: &PlanEntry) -> Self {
        Self {
            exercise_id: entry.movement().as_str().to_owned(),
            targets: TargetsOut::from(entry.targets()),
        }
    }
}

// A line of a routine, whose place counts from one.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RoutineLineOut {
    position: usize,
    #[serde(flatten)]
    entry: PlanEntryOut,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineOut {
    id: String,
    name: String,
    position: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_trained_at: Option<u64>,
    entries: Vec<RoutineLineOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending_proposal: Option<ProposalSummaryOut>,
}

impl RoutineOut {
    pub fn without_proposal(self) -> RoutineOut {
        RoutineOut {
            pending_proposal: None,
            ..self
        }
    }
}

impl From<&ProgramDay> for RoutineOut {
    fn from(day: &ProgramDay) -> Self {
        let routine = day.routine();
        let entries = (1..).zip(routine.entries()).map(|(position, entry)| RoutineLineOut {
            position,
            entry: PlanEntryOut::from(entry),
        });

        Self {
            id: routine.id().as_str().to_owned(),
            name: routine.name().as_str().to_owned(),
            position: routine.position(),
            revision: routine.revision().map(|revision| revision.count()),
            last_trained_at: day.last_trained_at().map(|at| at.millis()),
            entries: entries.collect(),
            pending_proposal: day.pending().map(ProposalSummaryOut::from),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProposalSourceOut {
    door: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    connection: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread: Option<String>,
}

impl From<&ProposalSource> for ProposalSourceOut {
    fn from(source: &ProposalSource) -> Self {
        Self {
            door: source.door().name(),
            connection: source.connection().map(str::to_owned),
            agent: source.agent().map(str::to_owned),
            thread: source.thread().map(|thread| thread.as_str().to_owned()),
        }
    }
}

// A proposal as its routine's row tells of it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalSummaryOut {
    id: String,
    routine_id: String,
    intent: &'static str,
    state: &'static str,
    summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    change_count: Option<u32>,
    source: ProposalSourceOut,
}

impl From<&RoutineProposal> for ProposalSummaryOut {
    fn from(held: &RoutineProposal) -> Self {
        let proposal = held.proposal();
        Self {
            id: held.id().as_str().to_owned(),
            routine_id: held.routine().as_str().to_owned(),
            intent: held.intent().name(),
            state: proposal.state().name(),
            summary: proposal.summary().to_owned(),
            change_count: proposal.change_count(),
            source: ProposalSourceOut::from(proposal.source()),
        }
    }
}

// A line of a proposal, whose place counts from one; a line it would take out says how often the movement was logged.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLineOut {
    position: usize,
    kind: &'static str,
    exercise_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<TargetsOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<TargetsOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    logged_sets: Option<usize>,
}

impl DiffLineOut {
    pub fn new(position: usize, line: &DiffLine, logged_count: usize) -> DiffLineOut {
        let logged_sets = match line.change() {
            LineChange::Removed => Some(logged_count),
            LineChange::Kept | LineChange::Added | LineChange::Retargeted => None,
        };

        DiffLineOut {
            position,
            kind: line.change().name(),
            exercise_id: line.movement().as_str().to_owned(),
            before: line.before().map(TargetsOut::from),
            after: line.after().map(TargetsOut::from),
            logged_sets,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalOut {
    #[serde(flatten)]
    summary: ProposalSummaryOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    settled_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_revision: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_name: Option<String>,
    name: String,
    changes: Vec<DiffLineOut>,
}

impl From<&ProposalRead> for ProposalOut {
    fn from(read: &ProposalRead) -> Self {
        let held = read.proposal();
        let proposal = held.proposal();
        let changes = (1..).zip(proposal.changes().lines()).map(|(position, line)| {
            DiffLineOut::new(position, line, read.logged_count(line.movement()))
        });

        Self {
            summary: ProposalSummaryOut::from(held),
            settled_at: proposal.settled_at().map(|at| at.millis()),
            base_revision: proposal.base_revision().map(|revision| revision.count()),
            base_name: held.base_name().map(|name| name.as_str().to_owned()),
            name: held.name().as_str().to_owned(),
            changes: changes.collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlanOut {
    routine: String,
    entries: Vec<PlanEntryOut>,
}

impl From<&Plan> for PlanOut {
    fn from(plan: &Plan) -> Self {
        Self {
            routine: plan.routine_name().to_owned(),
            entries: plan.entries().iter().map(PlanEntryOut::from).collect(),
        }
    }
}

// A workout without its sets. `routineName` is the name a person gave it since; its plan keeps the routine's own.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOut {
    id: String,
    started_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    finished_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    routine_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    plan: Option<PlanOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    routine_name: Option<String>,
}

impl From<&Workout> for SessionOut {
    fn from(workout: &Workout) -> Self {
        Self {
            id: workout.id().as_str().to_owned(),
            started_at: workout.started_at().millis(),
            finished_at: workout.finish().as_ref().map(Finish::at).map(|at| at.millis()),
            routine_id: workout.routine().map(|routine| routine.as_str().to_owned()),
            plan: workout.plan().map(PlanOut::from),
            routine_name: workout.display_name().map(str::to_owned),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetOut {
    id: String,
    exercise_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    set_number: Option<u32>,
    weight_kg: NumberOut,
    reps: u32,
    note: String,
    completed_at: u64,
}

impl From<&LoggedSet> for SetOut {
    fn from(set: &LoggedSet) -> Self {
        Self {
            id: set.id().as_str().to_owned(),
            exercise_id: set.movement().as_str().to_owned(),
            set_number: set.number().map(|number| number.count()),
            weight_kg: NumberOut::new(set.load().kg()),
            reps: set.reps().count(),
            note: set.note().to_owned(),
            completed_at: set.completed_at().millis(),
        }
    }
}

// A workout whole, with what it came to where that was asked.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorkoutOut {
    session: SessionOut,
    sets: Vec<SetOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    review: Option<ReviewOut>,
}

impl From<&WorkoutRead> for WorkoutOut {
    fn from(read: &WorkoutRead) -> Self {
        Self {
            session: SessionOut::from(read.workout().workout()),
            sets: read.workout().sets().iter().map(SetOut::from).collect(),
            review: read.review().map(ReviewOut::from),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReviewOut {
    stats: ReviewStatsOut,
    slight: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    record: Option<RecordOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    against: Option<ComparisonOut>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewStatsOut {
    duration_ms: u128,
    working_sets: usize,
    #[serde(rename = "topE1rm")]
    top_estimate_kg: Option<NumberOut>,
}

impl From<&Review> for ReviewOut {
    fn from(review: &Review) -> Self {
        let stats = ReviewStatsOut {
            duration_ms: review.length().as_millis(),
            working_sets: review.set_count(),
            top_estimate_kg: review.top_estimate_kg().map(Estimate::stated).map(NumberOut::new),
        };

        Self {
            stats,
            slight: review.is_slight(),
            record: review.record().map(RecordOut::from),
            against: review.comparison().map(ComparisonOut::from),
        }
    }
}

// What a workout did that none before it had: the new number and the one it passed, each in the record's own measure.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordOut {
    kind: &'static str,
    exercise_id: String,
    value: Option<NumberOut>,
    weight_kg: NumberOut,
    reps: u32,
    previous: Option<NumberOut>,
    previous_at: u64,
}

impl From<&PersonalRecord> for RecordOut {
    fn from(record: &PersonalRecord) -> Self {
        let measured = |mark: Mark| match record.kind() {
            RecordKind::Estimate => mark.stated_kg().map(NumberOut::new),
            RecordKind::Heaviest => Some(NumberOut::new(mark.load().kg())),
            RecordKind::RepsAtLoad => Some(NumberOut::new(f64::from(mark.reps().count()))),
        };

        Self {
            kind: record.kind().name(),
            exercise_id: record.movement().as_str().to_owned(),
            value: measured(record.mark()),
            weight_kg: NumberOut::new(record.mark().load().kg()),
            reps: record.mark().reps().count(),
            previous: measured(record.previous()),
            previous_at: record.previous().at().millis(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonOut {
    session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    routine: Option<String>,
    started_at: u64,
    movements: Vec<ComparedMovementOut>,
}

impl From<&Comparison> for ComparisonOut {
    fn from(comparison: &Comparison) -> Self {
        let previous = comparison.previous();
        Self {
            session_id: previous.id().as_str().to_owned(),
            routine: previous.shown_name().map(str::to_owned),
            started_at: previous.started_at().millis(),
            movements: comparison.movements().iter().map(ComparedMovementOut::from).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparedMovementOut {
    exercise_id: String,
    now: TopSetOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<TopSetOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    planned: Option<TargetsOut>,
}

impl From<&ComparedMovement> for ComparedMovementOut {
    fn from(movement: &ComparedMovement) -> Self {
        Self {
            exercise_id: movement.movement().as_str().to_owned(),
            now: TopSetOut::from(movement.now()),
            before: movement.before().map(TopSetOut::from),
            planned: movement.planned().map(|entry| TargetsOut::scheme(entry.targets())),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopSetOut {
    weight_kg: NumberOut,
    reps: u32,
    sets: usize,
}

impl From<TopSet> for TopSetOut {
    fn from(top: TopSet) -> Self {
        Self {
            weight_kg: NumberOut::new(top.load().kg()),
            reps: top.reps().count(),
            sets: top.count(),
        }
    }
}

// A set by its load and reps alone.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformedOut {
    weight_kg: NumberOut,
    reps: u32,
}

impl From<&PerformedSet> for PerformedOut {
    fn from(set: &PerformedSet) -> Self {
        Self {
            weight_kg: NumberOut::new(set.load().kg()),
            reps: set.reps().count(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovementFactOut {
    exercise_id: String,
    top_set: PerformedOut,
    #[serde(rename = "topE1rm")]
    top_estimate_kg: Option<NumberOut>,
}

impl From<&MovementFact> for MovementFactOut {
    fn from(fact: &MovementFact) -> Self {
        Self {
            exercise_id: fact.movement().as_str().to_owned(),
            top_set: PerformedOut::from(fact.heaviest()),
            top_estimate_kg: fact.top_estimate_kg().map(Estimate::stated).map(NumberOut::new),
        }
    }
}

// The workout's heaviest set, with the movement it was done on.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeaviestSetOut {
    exercise_id: String,
    #[serde(flatten)]
    set: PerformedOut,
}

// A row of the log. A number that cannot be told is null, which no zero stands for.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRowOut {
    id: String,
    started_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    finished_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    routine_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    routine_name: Option<String>,
    set_count: usize,
    working_set_count: usize,
    tonnage_kg: Option<NumberOut>,
    exercises: Vec<String>,
    movements: Vec<MovementFactOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_set: Option<HeaviestSetOut>,
    #[serde(rename = "topE1rm")]
    top_estimate_kg: Option<NumberOut>,
    record: bool,
    closed_itself: bool,
}

impl From<&LogRow> for LogRowOut {
    fn from(row: &LogRow) -> Self {
        let workout = row.workout();
        let progress = row.progress();
        let top_set = progress.heaviest().map(|fact| HeaviestSetOut {
            exercise_id: fact.movement().as_str().to_owned(),
            set: PerformedOut::from(fact.heaviest()),
        });

        Self {
            id: workout.id().as_str().to_owned(),
            started_at: workout.started_at().millis(),
            finished_at: workout.finish().as_ref().map(Finish::at).map(|at| at.millis()),
            routine_id: workout.routine().map(|routine| routine.as_str().to_owned()),
            routine_name: workout.shown_name().map(str::to_owned),
            set_count: row.set_count(),
            working_set_count: row.set_count(),
            tonnage_kg: row.tonnage_kg().map(NumberOut::new),
            exercises: row.movement_names().iter().cloned().collect(),
            movements: progress.movements().iter().map(MovementFactOut::from).collect(),
            top_set,
            top_estimate_kg: progress.top_estimate_kg().map(Estimate::stated).map(NumberOut::new),
            record: row.earned_record(),
            closed_itself: row.closed_itself(),
        }
    }
}

// A set that stands in a movement's line: when, and the estimate it earned where it earned one.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkOut {
    at: u64,
    weight_kg: NumberOut,
    reps: u32,
    #[serde(rename = "e1rm", skip_serializing_if = "Option::is_none")]
    estimate_kg: Option<NumberOut>,
}

impl From<&Mark> for MarkOut {
    fn from(mark: &Mark) -> Self {
        Self {
            at: mark.at().millis(),
            weight_kg: NumberOut::new(mark.load().kg()),
            reps: mark.reps().count(),
            estimate_kg: mark.stated_kg().map(NumberOut::new),
        }
    }
}

// What a batch of sets came to, each with the number the server gave it where it still stands.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoggedBatchOut {
    session_id: String,
    applied: bool,
    replayed: bool,
    session_deleted: bool,
    sets: Vec<LoggedSetOut>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoggedSetOut {
    id: String,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    set_number: Option<u32>,
}

impl LoggedBatchOut {
    // `sent` are the sets in the order they came; `stored` is their workout as it stands, none once it is deleted.
    pub fn new(
        workout: &WorkoutId,
        sent: &[LoggedSet],
        batch: &LoggedBatch,
        stored: Option<&LoggedWorkout>,
    ) -> LoggedBatchOut {
        let kept = stored.map(LoggedWorkout::sets).unwrap_or_default();
        let sets = sent.iter().zip(batch.statuses()).map(|(set, status)| {
            let kept = kept.iter().find(|kept| kept.id() == set.id());
            LoggedSetOut {
                id: set.id().as_str().to_owned(),
                status: status.name(),
                set_number: kept.and_then(LoggedSet::number).map(|number| number.count()),
            }
        });

        LoggedBatchOut {
            session_id: workout.as_str().to_owned(),
            applied: true,
            replayed: batch.is_replayed(),
            session_deleted: batch.is_workout_deleted(),
            sets: sets.collect(),
        }
    }
}

// A proposal as the tools that make one answer it: where the person settles it, and what that means for the agent.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposedOut {
    proposal: ProposalOut,
    review_url: String,
    note: String,
}

impl ProposedOut {
    pub fn new(read: &ProposalRead, origin: &AppOrigin) -> ProposedOut {
        let held = read.proposal();

        ProposedOut {
            proposal: ProposalOut::from(read),
            review_url: origin.proposal_url(held.id()),
            note: ProposedOut::standing(held),
        }
    }

    // A proposal only ever changes the routine by the person's hand, which an agent that reports back must say.
    pub fn standing(held: &RoutineProposal) -> String {
        match held.proposal().state() {
            ProposalState::Pending => format!(
                "Nothing has changed. {} still reads exactly as it did, and this proposal is waiting in the lifter's \
                 app until they open it and tap Apply \u{2014} no tool on this connection can apply it. Say so when \
                 you answer: the routine is unchanged and something is waiting for them.",
                held.base_name().map_or("The routine", |name| name.as_str())
            ),
            ProposalState::Applied => "This proposal was already applied by the lifter \u{2014} this is the record of \
                                       it, not a second change."
                .to_owned(),
            ProposalState::Dismissed => "The lifter rejected this proposal. Nothing changed. It stays in the \
                                         routine's history. Do not resend the same id; propose again only if you have \
                                         something different to say."
                .to_owned(),
            ProposalState::Superseded { by: Some(later) } => format!(
                "This proposal was superseded \u{2014} proposal {} took its place, so it can no longer be applied. \
                 Nothing was changed by it. Read the routine again with gym_list_routines before you propose \
                 anything else.",
                later.as_str()
            ),
            ProposalState::Superseded { by: None } => "This proposal was superseded \u{2014} the routine moved after \
                                                       it was minted, so it can no longer be applied. Read the \
                                                       routine again with gym_list_routines before you propose \
                                                       anything else."
                .to_owned(),
        }
    }
}
