use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use crate::errors::Refusal;
use crate::ids::{
    MovementId, RoutineId, RoutineProposalId, ThreadId, WorkoutId, WorkoutProposalId,
};
use crate::plan::{PlanEntry, Targets};
use crate::routine::Routine;
use crate::time::EpochMillis;
use crate::values::{Name, Revision, Words};
use crate::workout::LoggedWorkout;

// Where a change was asked for: the app's own Coach, or an agent the person connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    Ask,
    Mcp,
}

impl Door {
    pub fn all() -> [Door; 2] {
        [Door::Ask, Door::Mcp]
    }

    pub fn name(self) -> &'static str {
        match self {
            Door::Ask => "ask",
            Door::Mcp => "mcp",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposalSource {
    door: Door,
    connection: String,
    agent: Words,
    thread: Option<ThreadId>,
}

impl ProposalSource {
    pub fn new(
        door: Door,
        connection: Option<String>,
        agent: Option<String>,
        thread: Option<ThreadId>,
    ) -> ProposalSource {
        ProposalSource {
            door,
            connection: connection.unwrap_or_default(),
            agent: agent.map(Words::new).unwrap_or_default(),
            thread,
        }
    }

    pub fn door(&self) -> Door {
        self.door
    }

    pub fn connection(&self) -> Option<&str> {
        Some(self.connection.as_str()).filter(|connection| !connection.is_empty())
    }

    pub fn agent(&self) -> Option<&str> {
        Some(self.agent.as_str()).filter(|agent| !agent.is_empty())
    }

    pub fn thread(&self) -> Option<&ThreadId> {
        self.thread.as_ref()
    }

    pub fn without_thread(self) -> ProposalSource {
        ProposalSource {
            thread: None,
            ..self
        }
    }

    // A device proposes for its own Coach alone, and names no connection and no agent.
    pub fn is_a_device_s(&self) -> bool {
        self.door == Door::Ask && self.connection().is_none() && self.agent().is_none()
    }

    // Whether a newer proposal from the other source takes the place of one from this source.
    pub fn is_the_same_as(&self, other: &ProposalSource) -> bool {
        self.door == other.door && self.connection == other.connection
    }
}

// Where a proposal stands. One superseded by an edit names no newer proposal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ProposalState<I> {
    #[default]
    Pending,
    Applied,
    Dismissed,
    Superseded {
        by: Option<I>,
    },
}

impl<I> ProposalState<I> {
    pub fn name(&self) -> &'static str {
        match self {
            ProposalState::Pending => "pending",
            ProposalState::Applied => "applied",
            ProposalState::Dismissed => "dismissed",
            ProposalState::Superseded { .. } => "superseded",
        }
    }
}

// Why a proposal can no longer be applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outdated {
    Replaced,
    RoutineChanged,
    Superseded,
    WorkoutFinished,
    WorkoutChanged,
    WorkoutMoved,
}

impl Outdated {
    pub fn all() -> [Outdated; 6] {
        [
            Outdated::Replaced,
            Outdated::RoutineChanged,
            Outdated::Superseded,
            Outdated::WorkoutFinished,
            Outdated::WorkoutChanged,
            Outdated::WorkoutMoved,
        ]
    }

    pub fn named(name: &str) -> Option<Outdated> {
        Outdated::all().into_iter().find(|outdated| outdated.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Outdated::Replaced => "replaced",
            Outdated::RoutineChanged => "routine-changed",
            Outdated::Superseded => "superseded",
            Outdated::WorkoutFinished => "workout-finished",
            Outdated::WorkoutChanged => "workout-changed",
            Outdated::WorkoutMoved => "workout-moved",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineChange {
    Kept,
    Added,
    Removed,
    Retargeted,
}

impl LineChange {
    pub fn all() -> [LineChange; 4] {
        [
            LineChange::Kept,
            LineChange::Added,
            LineChange::Removed,
            LineChange::Retargeted,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            LineChange::Kept => "kept",
            LineChange::Added => "added",
            LineChange::Removed => "removed",
            LineChange::Retargeted => "retargeted",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffLine {
    change: LineChange,
    movement: MovementId,
    before: Option<Targets>,
    after: Option<Targets>,
}

impl DiffLine {
    pub fn new(
        change: LineChange,
        movement: MovementId,
        before: Option<Targets>,
        after: Option<Targets>,
    ) -> DiffLine {
        DiffLine {
            change,
            movement,
            before,
            after,
        }
    }

    pub fn change(&self) -> LineChange {
        self.change
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn before(&self) -> Option<&Targets> {
        self.before.as_ref()
    }

    pub fn after(&self) -> Option<&Targets> {
        self.after.as_ref()
    }
}

// What a document would change in the lines it was proposed over: its own lines in order, then the ones it drops.
#[derive(Clone, Debug, PartialEq)]
pub struct Diff(Vec<DiffLine>);

impl Diff {
    pub fn new(base: &[PlanEntry], document: &[PlanEntry]) -> Diff {
        let mut unmatched: Vec<&PlanEntry> = base.iter().collect();

        let mut lines = Vec::with_capacity(base.len() + document.len());
        for entry in document {
            let movement = entry.movement().clone();
            let after = Some(entry.targets().clone());
            let matched = unmatched.iter().position(|line| line.movement() == entry.movement());
            let Some(matched) = matched.map(|at| unmatched.remove(at)) else {
                lines.push(DiffLine::new(LineChange::Added, movement, None, after));
                continue;
            };

            let change = match matched.targets() == entry.targets() {
                true => LineChange::Kept,
                false => LineChange::Retargeted,
            };
            let before = Some(matched.targets().clone());
            lines.push(DiffLine::new(change, movement, before, after));
        }

        for entry in unmatched {
            let before = Some(entry.targets().clone());
            lines.push(DiffLine::new(
                LineChange::Removed,
                entry.movement().clone(),
                before,
                None,
            ));
        }

        Diff(lines)
    }

    // A diff as a proposal's record holds it, which its rule compares with the one it works out.
    pub fn held(lines: Vec<DiffLine>) -> Diff {
        Diff(lines)
    }

    pub fn lines(&self) -> &[DiffLine] {
        &self.0
    }

    pub fn document(&self) -> Vec<PlanEntry> {
        self.0
            .iter()
            .filter(|line| line.change != LineChange::Removed)
            .map(|line| {
                PlanEntry::new(
                    line.movement.clone(),
                    line.after.clone().unwrap_or_default(),
                )
            })
            .collect()
    }

    // The movements the document takes out, each once however many of its lines go.
    pub fn removed(&self) -> BTreeSet<MovementId> {
        self.0
            .iter()
            .filter(|line| line.change == LineChange::Removed)
            .map(|line| line.movement.clone())
            .collect()
    }

    // A line the document lacks is one taken out, so a forgotten line would be lost: it takes out what the ask names alone.
    pub fn refuse_unnamed(&self, removes: &BTreeSet<MovementId>) -> Result<(), Refusal> {
        let removed = self.removed();
        if removed == *removes {
            return Ok(());
        }

        Err(Refusal::ProposalRemovesDiffer {
            unnamed: removed.difference(removes).cloned().collect(),
            kept: removes.difference(&removed).cloned().collect(),
        })
    }

    // What a card, a sheet and a receipt count: every line not kept, and every kept line that moved.
    pub fn change_count(&self, base: &[PlanEntry]) -> u32 {
        let changed = self.0.iter().filter(|line| line.change != LineChange::Kept).count();
        let moved = self
            .moved(base)
            .into_iter()
            .filter(|place| self.0[place.to].change == LineChange::Kept)
            .count();

        (changed + moved) as u32
    }

    // Where in the base each line stood that the document moved, by its place among these lines, both counted from none.
    pub fn moves(&self, base: &[PlanEntry]) -> BTreeMap<usize, usize> {
        self.moved(base).into_iter().map(|place| (place.to, place.from)).collect()
    }

    // The lines the document moved: the ones that cross a line at its old place, and the rest outside their longest run.
    fn moved(&self, base: &[PlanEntry]) -> Vec<Place> {
        let mut unmatched: Vec<(usize, &PlanEntry)> = base.iter().enumerate().collect();
        let mut retained = Vec::new();
        for (to, line) in self.0.iter().enumerate() {
            match line.change {
                LineChange::Added | LineChange::Removed => continue,
                LineChange::Kept | LineChange::Retargeted => {}
            }
            let matched =
                unmatched.iter().position(|(_, entry)| *entry.movement() == line.movement);
            if let Some(at) = matched {
                let (from, _) = unmatched.remove(at);
                retained.push(Place::new(from, to));
            }
        }

        let (standing, shifted): (Vec<Place>, Vec<Place>) =
            retained.into_iter().partition(|place| place.from == place.to);
        let (loose, crossed): (Vec<Place>, Vec<Place>) =
            shifted.into_iter().partition(|place| standing.iter().all(|held| place.follows(held)));

        let kept: BTreeSet<Place> = Place::longest_run(&loose).into_iter().collect();
        loose.into_iter().filter(|place| !kept.contains(place)).chain(crossed).collect()
    }
}

// Where a retained line stood in the base, and where it stands in the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    from: usize,
    to: usize,
}

impl Place {
    fn new(from: usize, to: usize) -> Place {
        Place { from, to }
    }

    // Whether the two lines keep their order from the base to the document.
    fn follows(&self, other: &Place) -> bool {
        (self.to < other.to) == (self.from < other.from)
    }

    // The longest run, in the document's order, that rises through the base; its first places come first of equal runs.
    fn longest_run(places: &[Place]) -> Vec<Place> {
        let mut runs: Vec<Vec<Place>> = Vec::with_capacity(places.len());
        for place in places.iter().rev() {
            let rest = runs
                .iter()
                .filter(|run| run.first().is_some_and(|next| next.from > place.from))
                .max_by(|left, right| Place::ranked(left, right))
                .cloned()
                .unwrap_or_default();
            runs.push([*place].into_iter().chain(rest).collect());
        }

        runs.into_iter().max_by(|left, right| Place::ranked(left, right)).unwrap_or_default()
    }

    fn ranked(left: &[Place], right: &[Place]) -> std::cmp::Ordering {
        let left_from = left.iter().map(|place| place.from);
        let right_from = right.iter().map(|place| place.from);
        left.len().cmp(&right.len()).then_with(|| right_from.cmp(left_from))
    }
}

// What the person says to a proposal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Apply,
    Dismiss,
}

// Where a proposal came to stand, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settlement<I> {
    proposal: I,
    state: ProposalState<I>,
    at: EpochMillis,
}

impl<I> Settlement<I> {
    pub fn new(proposal: I, state: ProposalState<I>, at: EpochMillis) -> Settlement<I> {
        Settlement {
            proposal,
            state,
            at,
        }
    }

    pub fn proposal(&self) -> &I {
        &self.proposal
    }

    pub fn state(&self) -> &ProposalState<I> {
        &self.state
    }

    pub fn at(&self) -> EpochMillis {
        self.at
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

// What every proposal is, whatever it is over: the lines it changes, who asked for them, and where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal<I> {
    id: I,
    changes: Diff,
    source: ProposalSource,
    summary: Words,
    created_at: Option<EpochMillis>,
    base_revision: Option<Revision>,
    change_count: Option<u32>,
    state: ProposalState<I>,
    settled_at: Option<EpochMillis>,
}

impl<I: Clone + PartialEq> Proposal<I> {
    pub fn new(id: I, changes: Diff, source: ProposalSource) -> Proposal<I> {
        Proposal {
            id,
            changes,
            source,
            summary: Words::default(),
            created_at: None,
            base_revision: None,
            change_count: None,
            state: ProposalState::Pending,
            settled_at: None,
        }
    }

    pub fn id(&self) -> &I {
        &self.id
    }

    pub fn changes(&self) -> &Diff {
        &self.changes
    }

    pub fn source(&self) -> &ProposalSource {
        &self.source
    }

    // Why, in the words of whoever proposed it, where they gave any.
    pub fn summary(&self) -> &str {
        self.summary.as_str()
    }

    pub fn created_at(&self) -> Option<EpochMillis> {
        self.created_at
    }

    // The revision it was proposed over, which the server freezes as it lands.
    pub fn base_revision(&self) -> Option<Revision> {
        self.base_revision
    }

    // Counted by the server as it lands, a rename among the changes.
    pub fn change_count(&self) -> Option<u32> {
        self.change_count
    }

    pub fn state(&self) -> &ProposalState<I> {
        &self.state
    }

    pub fn is_pending(&self) -> bool {
        self.state == ProposalState::Pending
    }

    pub fn settled_at(&self) -> Option<EpochMillis> {
        self.settled_at
    }

    // What the verdict makes of it: nothing more where it was given before. `outdated` is why an edit left it behind.
    pub fn settle(
        &self,
        verdict: Verdict,
        outdated: Outdated,
        now: EpochMillis,
    ) -> Result<Option<Settlement<I>>, Refusal> {
        let settled = match verdict {
            Verdict::Apply => ProposalState::Applied,
            Verdict::Dismiss => ProposalState::Dismissed,
        };
        if self.state == settled {
            return Ok(None);
        }

        match self.state {
            ProposalState::Pending => Ok(Some(Settlement::new(self.id.clone(), settled, now))),
            ProposalState::Applied | ProposalState::Dismissed => Err(Refusal::ProposalSettled {
                state: self.state.name(),
            }),
            ProposalState::Superseded { by: Some(_) } => {
                Err(Refusal::ProposalSuperseded(Outdated::Replaced))
            }
            ProposalState::Superseded { by: None } => Err(Refusal::ProposalSuperseded(outdated)),
        }
    }

    // A newer proposal takes the place of a pending one from the same source.
    pub fn replaced_by(&self, newer: &Proposal<I>, now: EpochMillis) -> Option<Settlement<I>> {
        if !self.source.is_the_same_as(&newer.source) {
            return None;
        }

        self.superseded(Some(newer.id.clone()), now)
    }

    // Nothing where it was settled before.
    pub fn superseded(&self, by: Option<I>, now: EpochMillis) -> Option<Settlement<I>> {
        if self.state != ProposalState::Pending {
            return None;
        }

        let state = ProposalState::Superseded { by };
        Some(Settlement::new(self.id.clone(), state, now))
    }

    pub fn with_base_revision(self, base_revision: Revision) -> Proposal<I> {
        Proposal {
            base_revision: Some(base_revision),
            ..self
        }
    }

    pub fn with_summary(self, summary: String) -> Proposal<I> {
        Proposal {
            summary: Words::new(summary),
            ..self
        }
    }

    pub fn with_created_at(self, created_at: EpochMillis) -> Proposal<I> {
        Proposal {
            created_at: Some(created_at),
            ..self
        }
    }

    pub fn with_change_count(self, change_count: u32) -> Proposal<I> {
        Proposal {
            change_count: Some(change_count),
            ..self
        }
    }

    pub fn with_state(self, state: ProposalState<I>) -> Proposal<I> {
        Proposal { state, ..self }
    }

    pub fn with_settled_at(self, settled_at: EpochMillis) -> Proposal<I> {
        Proposal {
            settled_at: Some(settled_at),
            ..self
        }
    }

    pub fn without_thread(self) -> Proposal<I> {
        Proposal {
            source: self.source.without_thread(),
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutineIntent {
    Revise,
    Remove,
}

impl RoutineIntent {
    pub fn all() -> [RoutineIntent; 2] {
        [RoutineIntent::Revise, RoutineIntent::Remove]
    }

    pub fn name(self) -> &'static str {
        match self {
            RoutineIntent::Revise => "revise",
            RoutineIntent::Remove => "remove",
        }
    }

    // The lines its document may hold: a revised routine keeps at least one, and a removal proposes none.
    pub fn line_bounds(self) -> RangeInclusive<usize> {
        match self {
            RoutineIntent::Revise => 1..=50,
            RoutineIntent::Remove => 0..=0,
        }
    }
}

// A change to a routine that waits on the person: the whole routine as it would read, or its removal.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutineProposal {
    routine: RoutineId,
    intent: RoutineIntent,
    name: Name,
    base_name: Option<Name>,
    proposal: Proposal<RoutineProposalId>,
}

impl RoutineProposal {
    pub fn new(
        routine: RoutineId,
        intent: RoutineIntent,
        name: Name,
        proposal: Proposal<RoutineProposalId>,
    ) -> RoutineProposal {
        RoutineProposal {
            routine,
            intent,
            name,
            base_name: None,
            proposal,
        }
    }

    pub fn id(&self) -> &RoutineProposalId {
        self.proposal.id()
    }

    pub fn routine(&self) -> &RoutineId {
        &self.routine
    }

    pub fn intent(&self) -> RoutineIntent {
        self.intent
    }

    pub fn name(&self) -> &Name {
        &self.name
    }

    pub fn proposal(&self) -> &Proposal<RoutineProposalId> {
        &self.proposal
    }

    // The name the routine had as this was proposed, which the server freezes as it lands.
    pub fn base_name(&self) -> Option<&Name> {
        self.base_name.as_ref()
    }

    pub fn with_base_name(self, base_name: Name) -> RoutineProposal {
        RoutineProposal {
            base_name: Some(base_name),
            ..self
        }
    }

    // What it is made over as it lands, a rename counted among its changes; nothing where the routine has no revision.
    pub fn base(&self, routine: &Routine) -> Option<ProposalBase> {
        let revision = routine.revision()?;

        Some(ProposalBase::new(revision, self.change_count_over(routine)))
    }

    // Every change it asks of a routine, a rename among them.
    pub fn change_count_over(&self, routine: &Routine) -> u32 {
        let line_change_count = self.proposal.changes().change_count(routine.entries());
        let name_change_count = u32::from(*routine.name() != self.name);

        line_change_count + name_change_count
    }

    pub fn with_base(self, base: &ProposalBase, base_name: Name) -> RoutineProposal {
        let proposal = self
            .proposal
            .with_base_revision(base.revision())
            .with_change_count(base.change_count());

        RoutineProposal {
            base_name: Some(base_name),
            proposal,
            ..self
        }
    }

    // Whether the routine moved past the revision this was proposed over, or is gone.
    pub fn is_behind(&self, routine: Option<&Routine>) -> bool {
        routine.is_none_or(|routine| routine.revision() != self.proposal.base_revision())
    }

    // Why it was superseded where no newer proposal says so: its routine changed, else the reason was never recorded.
    pub fn superseded_reason(&self, routine: Option<&Routine>) -> Outdated {
        match self.is_behind(routine) {
            true => Outdated::RoutineChanged,
            false => Outdated::Superseded,
        }
    }

    pub fn with_proposal(self, proposal: Proposal<RoutineProposalId>) -> RoutineProposal {
        RoutineProposal { proposal, ..self }
    }
}

// A change to the open workout's plan that waits on the person: the whole plan as it would read.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutProposal {
    workout: WorkoutId,
    proposal: Proposal<WorkoutProposalId>,
}

impl WorkoutProposal {
    // The lines its document may hold: a plan may be left with nothing more to do.
    pub const LINES: RangeInclusive<usize> = 0..=50;

    pub fn new(workout: WorkoutId, proposal: Proposal<WorkoutProposalId>) -> WorkoutProposal {
        WorkoutProposal { workout, proposal }
    }

    pub fn id(&self) -> &WorkoutProposalId {
        self.proposal.id()
    }

    pub fn workout(&self) -> &WorkoutId {
        &self.workout
    }

    pub fn proposal(&self) -> &Proposal<WorkoutProposalId> {
        &self.proposal
    }

    // Why it was superseded where no newer proposal says so: its workout is over, else its plan was revised.
    pub fn superseded_reason(&self, workout: Option<&LoggedWorkout>, now: EpochMillis) -> Outdated {
        match workout.is_none_or(|workout| workout.is_closed(now)) {
            true => Outdated::WorkoutFinished,
            false => Outdated::WorkoutChanged,
        }
    }

    // Why a pending one can no longer be applied to its workout, if it cannot.
    pub fn outdated(&self, workout: &LoggedWorkout, now: EpochMillis) -> Option<Outdated> {
        if workout.is_closed(now) {
            return Some(Outdated::WorkoutFinished);
        }
        if Some(workout.workout().plan_revision()) != self.proposal.base_revision() {
            return Some(Outdated::WorkoutChanged);
        }
        if workout.first_logged_change(&self.proposal.changes().document()).is_some() {
            return Some(Outdated::WorkoutMoved);
        }

        None
    }

    pub fn with_proposal(self, proposal: Proposal<WorkoutProposalId>) -> WorkoutProposal {
        WorkoutProposal { proposal, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::SetTarget;
    use crate::time::EpochMillis;
    use crate::values::TargetReps;
    use crate::workout::{ClosedBy, Finish, Workout};

    fn line(movement: &str, reps: i64) -> PlanEntry {
        let target = SetTarget::new(Some(TargetReps::new(reps).unwrap()), None);
        let targets = Targets::new(Some(vec![target]), None);
        PlanEntry::new(MovementId::new(movement).unwrap(), targets)
    }

    fn lines(movements: &[&str]) -> Vec<PlanEntry> {
        movements.iter().map(|movement| line(movement, 5)).collect()
    }

    #[test]
    fn a_diff_matches_each_proposed_line_to_the_first_one_of_its_movement_left() {
        let base = [
            line("squat", 5),
            line("press", 5),
            line("squat", 8),
            line("dip", 5),
        ];
        let document = [
            line("squat", 5),
            line("row", 5),
            line("squat", 5),
            line("press", 5),
        ];
        let diff = Diff::new(&base, &document);

        let read: Vec<(&str, &str)> = diff
            .lines()
            .iter()
            .map(|line| (line.change().name(), line.movement().as_str()))
            .collect();
        assert_eq!(
            read,
            [
                ("kept", "squat"),
                ("added", "row"),
                ("retargeted", "squat"),
                ("kept", "press"),
                ("removed", "dip"),
            ]
        );
        assert_eq!(diff.document(), document);
        assert_eq!(diff.lines()[2].before(), Some(base[2].targets()));
        assert_eq!(diff.lines()[2].after(), Some(document[2].targets()));
    }

    #[test]
    fn a_change_count_is_every_line_not_kept_and_every_kept_line_that_moved() {
        let count = |base: &[&str], document: &[&str]| {
            let base = lines(base);
            Diff::new(&base, &lines(document)).change_count(&base)
        };

        assert_eq!(
            count(&["squat", "press", "row"], &["squat", "press", "row"]),
            0
        );
        assert_eq!(
            count(&["squat", "press", "row"], &["press", "row", "squat"]),
            1
        );
        assert_eq!(
            count(&["squat", "press", "row"], &["row", "press", "squat"]),
            2
        );
        assert_eq!(
            count(
                &["squat", "press", "row"],
                &["dip", "squat", "press", "row"]
            ),
            1
        );
        assert_eq!(count(&["squat", "press", "row"], &["row"]), 2);
        assert_eq!(count(&["a", "b", "c", "d"], &["b", "a", "d", "c"]), 2);
    }

    #[test]
    fn a_verdict_settles_a_pending_proposal_and_one_given_again_changes_nothing() {
        let now = EpochMillis::new(1_800_000_600_000);
        let source = ProposalSource::new(Door::Ask, None, None, None);
        let pending = Proposal::new(1, Diff::new(&[], &[]), source);
        let settled = |state: ProposalState<i32>, verdict: Verdict| {
            let proposal = pending.clone().with_state(state);
            proposal.settle(verdict, Outdated::WorkoutChanged, now)
        };
        let lands = |state: ProposalState<i32>| Ok(Some(Settlement::new(1, state, now)));

        assert_eq!(
            settled(ProposalState::Pending, Verdict::Apply),
            lands(ProposalState::Applied)
        );
        assert_eq!(
            settled(ProposalState::Pending, Verdict::Dismiss),
            lands(ProposalState::Dismissed)
        );
        assert_eq!(settled(ProposalState::Applied, Verdict::Apply), Ok(None));
        assert_eq!(
            settled(ProposalState::Dismissed, Verdict::Dismiss),
            Ok(None)
        );

        let refusals = [
            settled(ProposalState::Applied, Verdict::Dismiss),
            settled(ProposalState::Dismissed, Verdict::Apply),
            settled(ProposalState::Superseded { by: Some(2) }, Verdict::Apply),
            settled(ProposalState::Superseded { by: Some(2) }, Verdict::Dismiss),
            settled(ProposalState::Superseded { by: None }, Verdict::Apply),
            settled(ProposalState::Superseded { by: None }, Verdict::Dismiss),
        ]
        .map(|answer| answer.unwrap_err().to_string());
        assert_eq!(
            refusals,
            [
                "the proposal is already applied",
                "the proposal is already dismissed",
                "the proposal is out of date: replaced",
                "the proposal is out of date: replaced",
                "the proposal is out of date: workout-changed",
                "the proposal is out of date: workout-changed",
            ]
        );
    }

    #[test]
    fn a_proposal_is_out_of_date_by_what_became_of_the_record_it_is_over() {
        let now = EpochMillis::new(1_800_000_600_000);
        let source = ProposalSource::new(Door::Ask, None, None, None);
        let revision = |count: i64| Revision::new(count).unwrap();

        let routine = Routine::new(
            RoutineId::new("routine-1").unwrap(),
            Name::new("Leg day"),
            lines(&["squat"]),
        );
        let id = RoutineProposalId::new("proposal-1").unwrap();
        let for_routine = RoutineProposal::new(
            routine.id().clone(),
            RoutineIntent::Remove,
            Name::new("Leg day"),
            Proposal::new(id, Diff::new(&[], &[]), source.clone()).with_base_revision(revision(3)),
        );
        let same = routine.clone().with_revision(revision(3));
        let edited = routine.with_revision(revision(4));
        assert_eq!(
            [Some(&edited), None, Some(&same)]
                .map(|routine| for_routine.superseded_reason(routine).name()),
            ["routine-changed", "routine-changed", "superseded"]
        );

        let workout = Workout::new(
            WorkoutId::new("workout-1").unwrap(),
            EpochMillis::new(1_800_000_000_000),
        );
        let id = WorkoutProposalId::new("proposal-2").unwrap();
        let for_workout = WorkoutProposal::new(
            workout.id().clone(),
            Proposal::new(id, Diff::new(&[], &[]), source),
        );
        let open = LoggedWorkout::new(workout, vec![]);
        let finished = open.clone().with_finish(Finish::new(now, Some(ClosedBy::Finish)));
        assert_eq!(
            [Some(&finished), None, Some(&open)]
                .map(|workout| for_workout.superseded_reason(workout, now).name()),
            ["workout-finished", "workout-finished", "workout-changed"]
        );
    }
}
