use device_kit::refusals::Refusals;
use product_gym::ids::{SetId, WorkoutId};
use product_gym::time::EpochMillis;
use product_gym::workout::{ClosedBy, Finish, NotedSet, NotedWorkout, Span, Workout};
use sync_core::json::Json;
use sync_replica::model::notice::ReadNotice;
use sync_replica_sqlite::function::LentStore;

use crate::catalogue::Catalogue;
use crate::errors::ReadError;
use crate::not_taken::copy::{Beginning, RefusedPart, WorkoutCopy};
use crate::records::{GymScope, HeldGym};
use crate::routines::Routines;
use crate::workout::discards::Discards;
use crate::workout::log::HeldLog;
use crate::workout::start::WorkoutStart;

// Why the account has not taken a workout, as far as a person is told and can mend it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WhyNotTaken {
    AccountWorkoutOpen,
    // It crosses another workout.
    Overlap,
    // Its times do not line up. The sets are those that were done outside of it.
    Undated { outside: Vec<SetId> },
    TooManySets { excess: usize },
    MovementGone,
    // The workout is there, and these sets of it are not.
    SetsMissed,
    // The workout was discarded, and these sets of it were done all the same.
    WorkoutDiscarded,
    ThereAlready,
    // What stood in its way is gone.
    Waits,
    // For what a person can mend only by leaving something out. The code is the account's own word for it.
    Other { code: String },
}

// What a person does first about a workout that was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remedy {
    KeepAsFinished,
    Fix,
    Retry,
}

// Where a workout that was not taken goes once it is sent again.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    // Under its own name, which the account has never taken.
    Own(Beginning),
    // Back into the workout that its sets missed.
    Missed(Workout),
    // Into a workout of their own, under a new name.
    Apart,
}

// A workout, or the sets that missed theirs, that the account has not taken.
#[derive(Clone, Debug, PartialEq)]
pub struct NotTakenWorkout {
    held: NotedWorkout,
    place: Place,
    parts: Vec<RefusedPart>,
    why: WhyNotTaken,
    // Whether the phone holds the whole log, without which nobody can say where its sets belong.
    is_placed: bool,
}

impl NotTakenWorkout {
    // As many as the account takes in one call.
    pub const MOST_SETS: usize = 200;

    // None where the log holds all of it by now.
    fn new(copy: &WorkoutCopy, gym: &GymBeside<'_>) -> Option<NotTakenWorkout> {
        let mut sets = copy.sets();
        sets.retain(|noted| gym.log.drawn().find_set(noted.set().id()).is_none());
        let first = sets.first()?.set().completed_at();
        let last = sets.last()?.set().completed_at();

        let logged = gym.log.drawn().find(copy.id()).map(|stored| stored.workout());
        let is_placed = gym.is_whole || logged.is_some() || copy.beginning().is_some();
        let place = match (copy.beginning(), logged) {
            (Some(_) | None, Some(workout)) => Place::Missed(gym.log.closed(workout)),
            (Some(beginning), None) => Place::Own(beginning.clone()),
            (None, None) => Place::Apart,
        };
        let workout = match &place {
            Place::Own(beginning) => {
                let routine = beginning.routine();
                let start =
                    WorkoutStart::new(copy.id().clone(), beginning.started_at(), routine.cloned());
                let workout = start.begun(routine.and_then(|id| gym.routines.find(id)));
                match copy.finished_at() {
                    // A finish at the rack lands no earlier than the last set.
                    Some(at) if beginning.is_start() => {
                        workout.with_finish(Finish::new(at.max(last), Some(ClosedBy::Finish)))
                    }
                    Some(at) => workout.with_finish(Finish::new(at, Some(ClosedBy::Finish))),
                    None => workout,
                }
            }
            Place::Missed(workout) => workout.clone(),
            Place::Apart => Workout::new(copy.id().clone(), first)
                .with_finish(Finish::new(last, Some(ClosedBy::Finish))),
        };

        let held = NotedWorkout::new(workout.clone(), sets.clone());
        let held = match held.logged().stale_finish(gym.log.now()) {
            Some(finish) => NotedWorkout::new(workout.with_finish(finish), sets),
            None => held,
        };
        let not_taken = NotTakenWorkout {
            held,
            place,
            parts: copy.parts().to_vec(),
            why: WhyNotTaken::Waits,
            is_placed,
        };
        let why = not_taken.why_now(gym);
        Some(NotTakenWorkout { why, ..not_taken })
    }

    // What the phone itself can see comes before the account's word, which may have been true only then.
    fn why_now(&self, gym: &GymBeside<'_>) -> WhyNotTaken {
        if let Some(trouble) = self.trouble(&gym.log.workouts(), gym.log.now(), gym.catalogue) {
            return trouble;
        }

        let Some(refusal) = self.parts.last().map(RefusedPart::refusal) else {
            return WhyNotTaken::Waits;
        };
        let other = || WhyNotTaken::Other {
            code: refusal.code().to_owned(),
        };
        match refusal.code() {
            "session-open" if self.is_account_training(gym) => WhyNotTaken::AccountWorkoutOpen,
            "session-overlap" if self.is_still_crossed(refusal.detail(), gym) => {
                WhyNotTaken::Overlap
            }
            "session-open" | "session-overlap" | "unknown-exercise" => WhyNotTaken::Waits,
            "bad-instant" => WhyNotTaken::Undated { outside: vec![] },
            "id-taken" | "id-spent" | "payload-conflict" => WhyNotTaken::ThereAlready,
            "session-finished" | "record-dead" | "parent-dead" | "unknown-record" => {
                match &self.place {
                    Place::Missed(_) => WhyNotTaken::SetsMissed,
                    Place::Apart if self.is_placed => WhyNotTaken::WorkoutDiscarded,
                    Place::Apart => WhyNotTaken::SetsMissed,
                    Place::Own(_) => other(),
                }
            }
            _ => other(),
        }
    }

    // Until the whole log is here, nobody can say that the account's workout is over.
    fn is_account_training(&self, gym: &GymBeside<'_>) -> bool {
        !gym.is_whole || gym.log.open().is_some()
    }

    // One the phone has not heard of yet may cross it still.
    fn is_still_crossed(&self, detail: Option<&Json>, gym: &GymBeside<'_>) -> bool {
        let crossed = detail.and_then(|detail| detail.get("sessionId")).and_then(Json::as_str);
        let crossed = crossed.and_then(|id| WorkoutId::new(id).ok());

        crossed.is_none_or(|id| gym.log.drawn().find(&id).is_none())
    }

    // What the account would refuse it for, as far as this phone can tell before it asks.
    pub fn trouble(
        &self,
        logged: &[NotedWorkout],
        now: EpochMillis,
        catalogue: &Catalogue,
    ) -> Option<WhyNotTaken> {
        let excess = self.held.sets().len().saturating_sub(NotTakenWorkout::MOST_SETS);
        if excess > 0 {
            return Some(WhyNotTaken::TooManySets { excess });
        }

        let mut sets = self.held.sets().iter().map(NotedSet::set);
        if sets.any(|set| catalogue.find(set.movement()).is_none()) {
            return Some(WhyNotTaken::MovementGone);
        }

        // The times of a workout that is there are the log's.
        if matches!(self.place, Place::Missed(_)) {
            return None;
        }
        // One that is open would end with its last set, and whether it crosses another is asked once it has ended.
        let workout = self.held.workout();
        let last = self.held.sets().iter().map(|noted| noted.set().completed_at()).max();
        let last = last.map_or(workout.started_at(), |last| last.max(workout.started_at()));
        let span = workout.span().unwrap_or(Span::new(workout.started_at(), last));
        let outside = self.outside(&span);
        if span.refuse_impossible(now).is_err() || !outside.is_empty() {
            return Some(WhyNotTaken::Undated { outside });
        }

        let mut spans = logged.iter().filter_map(|noted| noted.workout().span());
        let is_crossed = !workout.is_open() && spans.any(|other| span.crosses(&other));
        is_crossed.then_some(WhyNotTaken::Overlap)
    }

    fn outside(&self, span: &Span) -> Vec<SetId> {
        let sets = self.held.sets().iter().map(NotedSet::set);
        let outside = sets.filter(|set| span.refuse_outside(set.id(), set.completed_at()).is_err());

        outside.map(|set| set.id().clone()).collect()
    }

    pub fn with_held(self, held: NotedWorkout) -> NotTakenWorkout {
        NotTakenWorkout { held, ..self }
    }

    pub fn id(&self) -> &WorkoutId {
        self.held.id()
    }

    // The workout with the sets of it that were not taken.
    pub fn held(&self) -> &NotedWorkout {
        &self.held
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn parts(&self) -> &[RefusedPart] {
        &self.parts
    }

    pub fn why(&self) -> &WhyNotTaken {
        &self.why
    }

    // None where nothing is left but to discard it, or where the phone has yet to hear what became of its workout.
    pub fn remedy(&self) -> Option<Remedy> {
        if !self.is_placed {
            return None;
        }

        match &self.why {
            WhyNotTaken::AccountWorkoutOpen => match self.held.workout().is_open() {
                true => Some(Remedy::KeepAsFinished),
                false => Some(Remedy::Retry),
            },
            WhyNotTaken::Overlap
            | WhyNotTaken::Undated { .. }
            | WhyNotTaken::TooManySets { .. }
            | WhyNotTaken::MovementGone
            | WhyNotTaken::Other { .. } => Some(Remedy::Fix),
            WhyNotTaken::SetsMissed | WhyNotTaken::WorkoutDiscarded | WhyNotTaken::Waits => {
                Some(Remedy::Retry)
            }
            WhyNotTaken::ThereAlready => None,
        }
    }

    // Whether it goes again by itself: a workout that is over, whose start alone was refused, and only for another one that was open. Sent again it is no start any more, so it goes so once.
    pub fn goes_by_itself(&self) -> bool {
        let is_refused_start = match &self.place {
            Place::Own(beginning) => beginning.is_start(),
            Place::Missed(_) | Place::Apart => false,
        };
        let is_only_for_another = self.parts.last().map(|part| part.refusal().code())
            == Some("session-open")
            && matches!(
                self.why,
                WhyNotTaken::AccountWorkoutOpen | WhyNotTaken::Waits
            );

        is_refused_start && is_only_for_another && !self.held.workout().is_open()
    }
}

// What of the gym a workout that was not taken is read beside.
pub struct GymBeside<'g> {
    pub log: &'g HeldLog,
    pub routines: &'g Routines,
    pub catalogue: &'g Catalogue,
    // Whether all the person keeps in the gym is here.
    pub is_whole: bool,
}

// Every workout the account has not taken, the newest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotTakenWorkouts(Vec<NotTakenWorkout>);

impl NotTakenWorkouts {
    pub fn read(
        store: &mut LentStore<'_, '_>,
        gym: &HeldGym,
        log: &HeldLog,
        catalogue: &Catalogue,
    ) -> Result<NotTakenWorkouts, ReadError> {
        let refusals = Refusals::read(store, GymScope::PRODUCT)?;
        if refusals.all().is_empty() {
            return Ok(NotTakenWorkouts::default());
        }

        let discards = Discards::read(store)?;
        let beside = GymBeside {
            log,
            routines: &Routines::shown(gym.drawn())?,
            catalogue,
            is_whole: GymScope::new()?.is_whole(store)?,
        };

        Ok(NotTakenWorkouts::new(&refusals, &discards, &beside))
    }

    // What a person discarded themselves is not told as something they may lose.
    pub fn new(refusals: &Refusals, discards: &Discards, gym: &GymBeside<'_>) -> NotTakenWorkouts {
        let mut copies = WorkoutCopy::all(refusals);
        copies.retain(|copy| !discards.contains(copy.id().as_str()));
        let not_taken = copies.iter().filter_map(|copy| NotTakenWorkout::new(copy, gym));

        let mut workouts: Vec<NotTakenWorkout> = not_taken.collect();
        workouts.sort_by(|left, right| right.held.workout().compare_start(left.held.workout()));
        NotTakenWorkouts(workouts)
    }

    pub fn all(&self) -> &[NotTakenWorkout] {
        &self.0
    }

    pub fn find(&self, id: &WorkoutId) -> Option<&NotTakenWorkout> {
        self.0.iter().find(|not_taken| not_taken.id() == id)
    }

    pub fn count_going_by_themselves(&self) -> usize {
        self.0.iter().filter(|not_taken| not_taken.goes_by_itself()).count()
    }

    // Whether a refusal is told as a part of one of them.
    pub fn tell(&self, refusal: &ReadNotice) -> bool {
        let mut parts = self.0.iter().flat_map(NotTakenWorkout::parts);

        parts.any(|part| part.as_read() == refusal)
    }
}
