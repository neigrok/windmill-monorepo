use std::collections::BTreeSet;

use device_kit::draft::Draft;
use product_gym::errors::RecordRef;
use product_gym::ids::{MovementId, WorkoutId};
use product_gym::movement::{Movement, Seeds};
use product_gym::plan::{PlanEntry, SetTarget, Targets};
use product_gym::proposal::{DiffLine, LineChange};
use product_gym::reads::plan_changes::{PlanChanges, PlanOffer};
use product_gym::reads::review::{ComparedMovement, Review, TopSet};
use product_gym::reads::volume::{LoadsMoved, SetVolume};
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::values::RestSeconds;
use product_gym::workout::{LoggedWorkout, NotedSet, NotedWorkout, Workout};
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::catalogue::{Catalogue, FormerNames};
use crate::errors::{DraftError, ReadError, Refused, Unreadable};
use crate::movement_edit::HeldMovements;
use crate::records::HeldGym;
use crate::routine_save::{HeldRoutines, RoutineSave};
use crate::routines::Routines;
use crate::workout::log::{HeldLog, StoredWorkout};
use crate::workout::walk::Walk;

// One thing that became of a movement's line in the plan while the workout ran.
#[derive(Clone, Debug, PartialEq)]
pub enum LineRevision {
    Added,
    Removed,
    Moved,
    // One set by its place counted from none, where as many are asked as before and they are not all alike.
    OneSet {
        set: usize,
        before: SetTarget,
        after: SetTarget,
    },
    AllSets {
        before: Vec<SetTarget>,
        after: Vec<SetTarget>,
    },
    Rest {
        before: Option<RestSeconds>,
        after: Option<RestSeconds>,
    },
}

impl LineRevision {
    pub fn all(line: &DiffLine, is_moved: bool) -> Vec<LineRevision> {
        let (Some(before), Some(after)) = (line.before(), line.after()) else {
            return match line.after() {
                Some(_) => vec![LineRevision::Added],
                None => vec![LineRevision::Removed],
            };
        };

        let moved = is_moved.then_some(LineRevision::Moved);
        let retargeted = LineRevision::retargeted(before, after);
        let rested = (before.rest() != after.rest()).then(|| LineRevision::Rest {
            before: before.rest(),
            after: after.rest(),
        });
        moved.into_iter().chain(retargeted).chain(rested).collect()
    }

    fn retargeted(before: &Targets, after: &Targets) -> Vec<LineRevision> {
        let held = before.sets().unwrap_or_default();
        let asked = after.sets().unwrap_or_default();
        if held == asked {
            return Vec::new();
        }

        let is_straight = before.is_straight() && after.is_straight();
        if is_straight || held.len() != asked.len() {
            return vec![LineRevision::AllSets {
                before: held.to_vec(),
                after: asked.to_vec(),
            }];
        }

        let sets = held.iter().zip(asked).enumerate();
        let changed = sets.filter(|(_, (before, after))| before != after);
        let changed = changed.map(|(set, (before, after))| LineRevision::OneSet {
            set,
            before: *before,
            after: *after,
        });
        changed.collect()
    }
}

// What a movement is told beside: the plan it fell short of or, where no plan asked for sets, the last time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Beside<'m> {
    Planned(&'m PlanEntry),
    LastTime(TopSet),
}

// One movement of a workout that is over.
#[derive(Clone, Debug, PartialEq)]
pub struct ReceiptMovement {
    id: MovementId,
    movement: Option<Movement>,
    sets: Vec<NotedSet>,
    revisions: Vec<LineRevision>,
    compared: Option<ComparedMovement>,
}

impl ReceiptMovement {
    pub fn id(&self) -> &MovementId {
        &self.id
    }

    pub fn movement(&self) -> Option<&Movement> {
        self.movement.as_ref()
    }

    // None where it was planned and never begun.
    pub fn sets(&self) -> &[NotedSet] {
        &self.sets
    }

    // What the workout changed in its lines of the plan, none where it left them alone.
    pub fn revisions(&self) -> &[LineRevision] {
        &self.revisions
    }

    // Beside its plan and the last time, where the workout is long enough to say anything.
    pub fn compared(&self) -> Option<&ComparedMovement> {
        self.compared.as_ref()
    }

    // None once it met its plan, and where it is the first time.
    pub fn beside(&self) -> Option<Beside<'_>> {
        let compared = self.compared.as_ref()?;
        let planned = compared.planned().filter(|line| line.targets().sets().is_some());

        match planned {
            Some(line) => compared.fell_short().then_some(Beside::Planned(line)),
            None => compared.before().map(Beside::LastTime),
        }
    }
}

// How a workout that is over went.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutReceipt {
    workout: NotedWorkout,
    routine_name: Option<String>,
    movements: Vec<ReceiptMovement>,
    review: Review,
    volume_kg: Option<f64>,
    changes: Option<PlanChanges>,
    is_first: bool,
}

impl WorkoutReceipt {
    // None where the workout is still open, or not there.
    pub fn read(
        store: &mut LentStore<'_, '_>,
        seeds: &Seeds,
        id: &WorkoutId,
        now: EpochMillis,
    ) -> Result<Option<WorkoutReceipt>, ReadError> {
        let gym = HeldGym::read(store)?;
        let log = HeldLog::shown(&gym, now)?;
        let workouts = log.workouts();
        let ended = workouts.iter().find(|noted| noted.id() == id);
        let Some(ended) = ended.filter(|noted| !noted.workout().is_open()) else {
            return Ok(None);
        };

        let started_from = log.drawn().find(id).and_then(StoredWorkout::started_from);
        let walk = Walk::read(store, id)?;
        let routines = Routines::shown(gym.drawn())?;
        let routine = ended.workout().routine().and_then(|routine| routines.find(routine));
        let changes = PlanChanges::new(ended.workout(), walk.started(), routine, started_from);

        let former_names = FormerNames::read(store)?;
        let catalogue = Catalogue::shown(gym.drawn(), seeds, &former_names)?;
        Ok(Some(WorkoutReceipt::new(
            ended, &workouts, routine, changes, &catalogue,
        )))
    }

    // Beside every workout that is drawn, its own among them.
    pub fn new(
        ended: &NotedWorkout,
        workouts: &[NotedWorkout],
        routine: Option<&Routine>,
        changes: Option<PlanChanges>,
        catalogue: &Catalogue,
    ) -> WorkoutReceipt {
        let logged = ended.logged();
        let others = workouts.iter().filter(|other| other.id() != ended.id());
        let others: Vec<LoggedWorkout> = others.map(NotedWorkout::logged).collect();
        let review = Review::new(&logged, &others);

        let ids = WorkoutReceipt::listed(&logged, changes.as_ref());
        let compared = review.comparison().map(|comparison| comparison.movements());
        let movements = ids.into_iter().map(|id| ReceiptMovement {
            movement: catalogue.find(&id).cloned(),
            sets: ended.movement_sets(&id).into_iter().cloned().collect(),
            revisions: WorkoutReceipt::revisions(&id, changes.as_ref()),
            compared: compared
                .unwrap_or_default()
                .iter()
                .find(|compared| *compared.movement() == id)
                .cloned(),
            id,
        });

        WorkoutReceipt {
            routine_name: routine
                .map(|routine| routine.name().as_str())
                .or(ended.workout().shown_name())
                .map(str::to_owned),
            movements: movements.collect(),
            volume_kg: WorkoutReceipt::weighed(&logged, catalogue),
            is_first: others.is_empty(),
            workout: ended.clone(),
            review,
            changes,
        }
    }

    // The movements that were lifted, in the order they were begun, then the planned ones that never were, then the ones taken out of the plan.
    fn listed(logged: &LoggedWorkout, changes: Option<&PlanChanges>) -> Vec<MovementId> {
        let lines = changes.map(|changes| changes.diff().lines()).unwrap_or_default().iter();
        let removed = lines.filter(|line| line.change() == LineChange::Removed);
        let planned = logged.workout().planned().iter().map(|line| line.movement());
        let every = logged.movements().into_iter().chain(planned);

        let mut ids: Vec<MovementId> = Vec::new();
        for id in every.chain(removed.map(DiffLine::movement)) {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        ids
    }

    fn revisions(id: &MovementId, changes: Option<&PlanChanges>) -> Vec<LineRevision> {
        let Some(changes) = changes else {
            return Vec::new();
        };

        let moved: BTreeSet<usize> = changes.diff().moved_lines(changes.base().entries());
        let lines = changes.diff().lines().iter().enumerate();
        let own = lines.filter(|(_, line)| line.movement() == id);
        own.flat_map(|(place, line)| LineRevision::all(line, moved.contains(&place))).collect()
    }

    fn weighed(logged: &LoggedWorkout, catalogue: &Catalogue) -> Option<f64> {
        let parts = logged.sets().iter().map(|set| {
            let moved = catalogue.find(set.movement()).map(LoadsMoved::new);
            SetVolume::new(set.id().clone(), set.load(), set.reps(), moved)
        });

        SetVolume::total_kg(parts.collect())
    }

    pub fn workout(&self) -> &Workout {
        self.workout.workout()
    }

    // Its routine's name as it stands, or the one it had as the workout began. None for one that followed none.
    pub fn routine_name(&self) -> Option<&str> {
        self.routine_name.as_deref()
    }

    pub fn movements(&self) -> &[ReceiptMovement] {
        &self.movements
    }

    pub fn review(&self) -> &Review {
        &self.review
    }

    // How long it took, in whole minutes. The shortest one took one.
    pub fn minutes(&self) -> u32 {
        let minutes = self.review.length().as_secs() / 60;

        u32::try_from(minutes).unwrap_or(u32::MAX).max(1)
    }

    // None where a set of it cannot be weighed.
    pub fn volume_kg(&self) -> Option<f64> {
        self.volume_kg
    }

    // Whether there is no other workout in the log.
    pub fn is_first(&self) -> bool {
        self.is_first
    }

    // None where the workout left its plan as it found it.
    pub fn changes(&self) -> Option<&PlanChanges> {
        self.changes.as_ref()
    }
}

// The plan of a workout that is over, on its way into the routine it came from.
pub struct PlanKeeping<'l> {
    id: &'l WorkoutId,
    log: &'l HeldLog,
}

impl<'l> PlanKeeping<'l> {
    pub fn new(id: &'l WorkoutId, log: &'l HeldLog) -> PlanKeeping<'l> {
        PlanKeeping { id, log }
    }

    // As the routine's editor would save it, and only while the routine stands as the workout started from it. None where the routine asks the same already.
    pub fn draft(
        &self,
        walk: &Walk,
        routines: &HeldRoutines,
        movements: &HeldMovements,
    ) -> Result<Option<Draft>, DraftError> {
        let standing = self.log.standing(self.id)?;
        let workout = standing.workout();
        if self.log.closed(workout).is_open() {
            return Err(Refused::WorkoutOpen(self.id.clone()).into());
        }

        let Some(routine) = workout.routine() else {
            return Err(Refused::Gone(RecordRef::Workout(self.id.clone())).into());
        };
        let Some(current) = routines.drawn().find(routine) else {
            return Err(Refused::Gone(RecordRef::Routine(routine.clone())).into());
        };

        let started_from = standing.started_from();
        let changes = PlanChanges::new(workout, walk.started(), Some(current), started_from);
        match changes.map_or(PlanOffer::Nothing, |changes| changes.offer()) {
            PlanOffer::Save => {
                let edited = current.clone().with_entries(workout.planned().to_vec());
                let save = RoutineSave::new(Some(current.clone()), edited, vec![]);
                Ok(save.draft(routines, movements)?)
            }
            PlanOffer::RoutineChanged => {
                Err(Refused::Stale(RecordRef::Routine(routine.clone())).into())
            }
            PlanOffer::Nothing => Ok(None),
        }
    }
}

// The receipt of a workout as the phone draws it at a moment.
pub struct ReadReceipt<'s> {
    seeds: &'s Seeds,
    id: WorkoutId,
    now: EpochMillis,
}

impl<'s> ReadReceipt<'s> {
    pub fn new(seeds: &'s Seeds, id: WorkoutId, now: EpochMillis) -> ReadReceipt<'s> {
        ReadReceipt { seeds, id, now }
    }
}

impl ReadingFunction for ReadReceipt<'_> {
    type Answer = Result<Option<WorkoutReceipt>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        ReadError::answered(WorkoutReceipt::read(store, self.seeds, &self.id, self.now))
    }
}

#[cfg(test)]
mod tests {
    use product_gym::values::{HeldLoad, TargetReps};
    use sync_core::json::Json;

    use super::*;
    use crate::cases::{Case, CaseFile};

    #[test]
    fn a_line_is_told_set_by_set_only_where_its_sets_are_not_all_alike() {
        let target = |reps: i64, kg: f64| {
            let load = HeldLoad::new(kg).unwrap();
            SetTarget::new(Some(TargetReps::new(reps).unwrap()), Some(load))
        };
        let revised = |before: &[SetTarget], after: &[SetTarget], is_moved: bool| {
            let asked = |sets: &[SetTarget]| Some(Targets::new(Some(sets.to_vec()), None));
            let id = MovementId::new("back-squat").unwrap();
            let line = DiffLine::new(LineChange::Retargeted, id, asked(before), asked(after));
            LineRevision::all(&line, is_moved)
        };
        let whole = |before: &[SetTarget], after: &[SetTarget]| LineRevision::AllSets {
            before: before.to_vec(),
            after: after.to_vec(),
        };

        let straight = [target(5, 80.0); 2];
        let heavier = [target(5, 90.0); 2];
        let ramp = [target(5, 80.0), target(3, 90.0)];
        let last = LineRevision::OneSet {
            set: 1,
            before: straight[1],
            after: ramp[1],
        };
        assert_eq!(
            revised(&straight, &heavier, false),
            [whole(&straight, &heavier)]
        );
        assert_eq!(revised(&straight, &ramp, true), [LineRevision::Moved, last]);
        assert_eq!(
            revised(&ramp, &ramp[..1], false),
            [whole(&ramp, &ramp[..1])]
        );
        assert_eq!(revised(&ramp, &ramp, false), []);
    }

    #[test]
    fn a_receipt_sums_a_workout_as_the_shared_cases_say() {
        let file = CaseFile::new(include_str!(
            "../../../../../api-contract/gym/domain/training-reads.json"
        ));

        let mut answered = 0;
        let readouts = file.cases().into_iter().filter(|case| case.verb() == "SessionReadout");
        for case in readouts {
            answered += 1;
            let name = case.name();
            let log = case.held_log();
            let workouts = log.workouts();
            let id = WorkoutId::new(Case::text(case.asked(), "sessionId").unwrap()).unwrap();

            let ended = workouts.iter().find(|noted| *noted.id() == id);
            let Some(ended) = ended else {
                assert_eq!(case.result(), Some(&Json::Null), "{name}");
                continue;
            };
            let catalogue = case.catalogue("drawn").unwrap();
            let receipt = WorkoutReceipt::new(ended, &workouts, None, None, &catalogue);

            let expected = case.result().unwrap();
            let number = |name: &str| {
                let number = expected.get(name).unwrap().as_number();
                number.map(|number| number.get())
            };
            let lifted = receipt.movements().iter();
            let lifted = lifted.filter(|movement| !movement.sets().is_empty()).count();
            let review = receipt.review();
            assert_eq!(
                receipt.routine_name(),
                Case::text(expected, "name"),
                "{name}"
            );
            assert_eq!(Some(lifted as f64), number("movementCount"), "{name}");
            assert_eq!(
                Some(review.set_count() as f64),
                number("workingSetCount"),
                "{name}"
            );
            let length = review.length().as_millis() as f64;
            assert_eq!(Some(length), number("durationMs"), "{name}");
            assert_eq!(receipt.volume_kg(), number("volumeKg"), "{name}");
            assert_eq!(review.top_estimate_kg(), number("topE1rm"), "{name}");
        }

        assert_eq!(answered, 4);
    }
}
