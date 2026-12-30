use std::collections::BTreeSet;

use crate::changes::{Change, Changes, SetCorrection};
use crate::errors::{RecordRef, Refusal};
use crate::ids::{MovementId, SetId, WorkoutId};
use crate::intent::Named;
use crate::time::EpochMillis;
use crate::values::{SetNumber, Words};
use crate::workout::{ClosedBy, Finish, LoggedSet, LoggedWorkout, NotedSet, Span, Workout};

// A set as a correction says it was: one the workout holds, or one that was never logged.
#[derive(Clone, Debug, PartialEq)]
pub struct CorrectedSet {
    movement: MovementId,
    correction: SetCorrection,
}

impl CorrectedSet {
    pub fn new(movement: MovementId, correction: SetCorrection) -> CorrectedSet {
        CorrectedSet {
            movement,
            correction,
        }
    }

    pub fn id(&self) -> &SetId {
        self.correction.set()
    }

    // The set it makes of itself where the workout holds none under its id.
    pub fn logged_into(&self, workout: &WorkoutId) -> NotedSet {
        let correction = &self.correction;
        let set = LoggedSet::new(
            correction.set().clone(),
            workout.clone(),
            self.movement.clone(),
            correction.load(),
            correction.reps(),
            correction.completed_at(),
        );

        let note = correction.note().unwrap_or_default().to_owned();
        NotedSet::new(correction.corrected(set), note)
    }
}

// A finished workout as the lifter says it went. The sets it leaves out are deleted unless it keeps them.
#[derive(Clone, Debug, PartialEq)]
pub struct CorrectWorkout {
    id: WorkoutId,
    span: Span,
    name: Option<Words>,
    sets: Vec<CorrectedSet>,
    keeps_other_sets: bool,
}

impl CorrectWorkout {
    pub fn new(
        id: WorkoutId,
        span: Span,
        name: Option<String>,
        sets: Vec<CorrectedSet>,
        keeps_other_sets: bool,
    ) -> CorrectWorkout {
        CorrectWorkout {
            id,
            span,
            name: name.map(Words::new),
            sets,
            keeps_other_sets,
        }
    }

    // `finished` are the finished workouts whose time may cross the corrected one.
    pub fn run(
        self,
        held: &Named<LoggedWorkout>,
        finished: &[Workout],
        now: EpochMillis,
    ) -> Result<Changes, Refusal> {
        let workout = held.standing(RecordRef::Workout(self.id.clone()))?;
        if workout.workout().is_open() {
            return Err(Refusal::WorkoutOpen(self.id));
        }
        if self.sets.is_empty() {
            return Err(Refusal::CorrectionEmpty(self.id));
        }

        let mut named: BTreeSet<&SetId> = BTreeSet::new();
        for set in &self.sets {
            if !named.insert(set.id()) {
                return Err(Refusal::SetNamedTwice(set.id().clone()));
            }
        }
        let mut numbers: BTreeSet<(&MovementId, SetNumber)> = BTreeSet::new();
        for set in &self.sets {
            let number = set.correction.number();
            if !numbers.insert((&set.movement, number)) {
                return Err(Refusal::SetNumberTwice {
                    movement: set.movement.clone(),
                    number,
                });
            }
        }

        self.span.refuse_impossible(now)?;
        for set in &self.sets {
            self.span.refuse_outside(set.id(), set.correction.completed_at())?;
        }
        self.span.refuse_overlap(&self.id, finished)?;

        let others: Vec<&LoggedSet> =
            workout.sets().iter().filter(|set| !named.contains(set.id())).collect();
        if self.keeps_other_sets {
            for set in &others {
                self.span.refuse_outside(set.id(), set.completed_at())?;

                let Some(number) = set.number() else {
                    continue;
                };
                if !numbers.insert((set.movement(), number)) {
                    return Err(Refusal::SetNumberTwice {
                        movement: set.movement().clone(),
                        number,
                    });
                }
            }
        }

        let mut changes = Changes::new(vec![Change::WorkoutCorrected {
            workout: self.id.clone(),
            started_at: self.span.started_at(),
            finish: Finish::new(self.span.finished_at(), Some(ClosedBy::Finish)),
            name: self.name.clone(),
        }]);
        for set in &self.sets {
            let Some(stored) = workout.sets().iter().find(|stored| stored.id() == set.id()) else {
                changes.add(Change::SetLogged(set.logged_into(&self.id)));
                continue;
            };

            if *stored.movement() != set.movement {
                return Err(Refusal::SetMovementChanged {
                    set: set.id().clone(),
                    held: stored.movement().clone(),
                    named: set.movement.clone(),
                });
            }
            changes.add(Change::SetCorrected(set.correction.clone()));
        }
        if !self.keeps_other_sets {
            for set in others {
                changes.add(Change::SetEnded(set.id().clone()));
            }
        }

        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::{HeldLoad, Reps};

    fn number(count: i64) -> SetNumber {
        SetNumber::new(count).unwrap()
    }

    fn logged(id: &str, movement: &str, count: i64) -> LoggedSet {
        LoggedSet::new(
            SetId::new(id).unwrap(),
            WorkoutId::new("workout-1").unwrap(),
            MovementId::new(movement).unwrap(),
            HeldLoad::new(100.0).unwrap(),
            Reps::new(5).unwrap(),
            EpochMillis::new(1_800_000_060_000),
        )
        .with_number(number(count))
    }

    fn corrected(id: &str, movement: &str, count: i64, completed_at: EpochMillis) -> CorrectedSet {
        let correction = SetCorrection::new(
            SetId::new(id).unwrap(),
            number(count),
            HeldLoad::new(105.0).unwrap(),
            Reps::new(3).unwrap(),
            None,
            completed_at,
        );
        CorrectedSet::new(MovementId::new(movement).unwrap(), correction)
    }

    // A workout of 1,800,000,000,000 to 1,800,003,600,000 with a squat and a press logged.
    fn finished() -> LoggedWorkout {
        let workout = Workout::new(
            WorkoutId::new("workout-1").unwrap(),
            EpochMillis::new(1_800_000_000_000),
        )
        .with_finish(Finish::new(EpochMillis::new(1_800_003_600_000), None));
        LoggedWorkout::new(
            workout,
            vec![
                logged("set-0001", "squat", 1),
                logged("set-0002", "press", 1),
            ],
        )
    }

    fn correct(span: Span, sets: Vec<CorrectedSet>, keeps_other_sets: bool) -> CorrectWorkout {
        let id = WorkoutId::new("workout-1").unwrap();
        CorrectWorkout::new(id, span, Some("Leg day".to_owned()), sets, keeps_other_sets)
    }

    #[test]
    fn a_correction_rewrites_the_sets_it_names_logs_new_ones_and_ends_the_rest() {
        let started_at = EpochMillis::new(1_800_000_000_000);
        let finished_at = EpochMillis::new(1_800_001_800_000);
        let span = Span::new(started_at, finished_at);
        let sets = vec![
            corrected("set-0001", "squat", 2, started_at),
            corrected("set-0003", "squat", 1, finished_at),
        ];
        let run = |keeps_other_sets: bool| {
            let correction = correct(span, sets.clone(), keeps_other_sets);
            correction.run(&Named::Alive(finished()), &[], finished_at)
        };

        let kept = Changes::new(vec![
            Change::WorkoutCorrected {
                workout: WorkoutId::new("workout-1").unwrap(),
                started_at,
                finish: Finish::new(finished_at, Some(ClosedBy::Finish)),
                name: Some(Words::new("Leg day".to_owned())),
            },
            Change::SetCorrected(sets[0].correction.clone()),
            Change::SetLogged(sets[1].logged_into(&WorkoutId::new("workout-1").unwrap())),
        ]);
        let mut replaced = kept.clone();
        replaced.add(Change::SetEnded(SetId::new("set-0002").unwrap()));

        assert_eq!(run(true), Ok(kept));
        assert_eq!(run(false), Ok(replaced));
    }

    #[test]
    fn a_correction_is_refused_over_a_workout_or_sets_it_does_not_fit() {
        let started_at = EpochMillis::new(1_800_000_000_000);
        let finished_at = EpochMillis::new(1_800_003_600_000);
        let span = Span::new(started_at, finished_at);
        let late = Span::new(EpochMillis::new(1_800_000_120_000), finished_at);
        let open = LoggedWorkout::new(
            Workout::new(WorkoutId::new("workout-1").unwrap(), started_at),
            vec![],
        );
        let crossed = Workout::new(WorkoutId::new("workout-2").unwrap(), started_at)
            .with_finish(Finish::new(finished_at, None));

        let refused = |held: Named<LoggedWorkout>,
                       span: Span,
                       sets: Vec<CorrectedSet>,
                       finished: &[Workout]| {
            let refusal = correct(span, sets, true).run(&held, finished, finished_at).unwrap_err();
            (refusal.code(), refusal.to_string())
        };
        let squat = |id: &str, count: i64| corrected(id, "squat", count, finished_at);
        let one = vec![squat("set-0001", 1)];
        let refusals = [
            refused(Named::Unknown, span, one.clone(), &[]),
            refused(Named::Dead, span, one.clone(), &[]),
            refused(Named::Alive(open), span, one.clone(), &[]),
            refused(Named::Alive(finished()), span, vec![], &[]),
            refused(
                Named::Alive(finished()),
                span,
                vec![squat("set-0001", 1), squat("set-0001", 2)],
                &[],
            ),
            refused(
                Named::Alive(finished()),
                span,
                vec![squat("set-0001", 1), squat("set-0003", 1)],
                &[],
            ),
            refused(
                Named::Alive(finished()),
                span,
                vec![squat("set-0003", 1)],
                &[],
            ),
            refused(Named::Alive(finished()), late, one.clone(), &[]),
            refused(
                Named::Alive(finished()),
                span,
                vec![corrected("set-0001", "press", 2, finished_at)],
                &[],
            ),
            refused(Named::Alive(finished()), span, one, &[crossed]),
        ];

        assert_eq!(
            refusals.each_ref().map(|(code, _)| *code),
            [
                "unknown-record",
                "record-dead",
                "session-open",
                "invalid",
                "invalid",
                "invalid",
                "invalid",
                "bad-instant",
                "invalid",
                "session-overlap"
            ]
        );
        assert_eq!(
            refusals.map(|(_, reason)| reason),
            [
                "the account holds no workout workout-1",
                "workout workout-1 is deleted",
                "workout workout-1 is open",
                "the correction of workout workout-1 names no set",
                "set set-0001 is named twice",
                "two sets of movement squat would be number 1",
                "two sets of movement squat would be number 1",
                "set set-0002 was done at 1800000060000, outside the workout's 1800000120000 to 1800003600000",
                "set set-0001 is of movement squat, not press",
                "its time crosses workout workout-2",
            ]
        );
    }
}
