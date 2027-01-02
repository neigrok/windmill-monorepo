use product_gym::ids::WorkoutId;
use product_gym::time::EpochMillis;
use product_gym::workout::{LoggedSet, LoggedWorkout, NotedSet, NotedWorkout, Workout};

use crate::errors::Unreadable;
use crate::records::{GymScope, GymView, HeldGym, StoredRecord};
use crate::workout::log::StoredWorkout;

// One workout with its sets, as an act on it is held to it at one moment: as it is drawn, and as it stands without what may still be undone. It holds no other workout of the log, so a rule that asks after those is not given this one.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldWorkout {
    drawn: StoredWorkout,
    drawn_sets: Vec<NotedSet>,
    stored: StoredWorkout,
    stored_sets: Vec<NotedSet>,
    now: EpochMillis,
}

impl HeldWorkout {
    // One of which nothing can be undone.
    pub fn new(workout: StoredWorkout, sets: Vec<NotedSet>, now: EpochMillis) -> HeldWorkout {
        HeldWorkout {
            stored: workout.clone(),
            stored_sets: sets.clone(),
            drawn: workout,
            drawn_sets: sets,
            now,
        }
    }

    // One that is only drawn, since its start may be undone, stands as it is drawn.
    pub fn with_stored(self, workout: Option<StoredWorkout>, sets: Vec<NotedSet>) -> HeldWorkout {
        HeldWorkout {
            stored: workout.unwrap_or(self.stored),
            stored_sets: sets,
            ..self
        }
    }

    // None where it is not drawn: it is gone, whatever may still be undone.
    pub fn shown(
        gym: &HeldGym,
        id: &WorkoutId,
        now: EpochMillis,
    ) -> Result<Option<HeldWorkout>, Unreadable> {
        let find = |view: &GymView| {
            let named = view.named(GymScope::WORKOUT, id.as_str(), StoredRecord::workout);
            named.map(|named| named.alive().cloned())
        };
        let Some(drawn) = find(gym.drawn())? else {
            return Ok(None);
        };
        let held = HeldWorkout::new(drawn, gym.drawn().sets(id)?, now);

        Ok(Some(match gym.undone() {
            Some(stored) => held.with_stored(find(stored)?, stored.sets(id)?),
            None => held,
        }))
    }

    // The workout a person is in. Whether one that nobody finished is over is told by its sets, so those of no other are read.
    pub fn open(gym: &HeldGym, now: EpochMillis) -> Result<Option<HeldWorkout>, Unreadable> {
        let mut unfinished = Vec::new();
        for drawn in gym.drawn().records(GymScope::WORKOUT, StoredRecord::workout)? {
            if drawn.workout().is_open() {
                unfinished.extend(HeldWorkout::shown(gym, drawn.workout().id(), now)?);
            }
        }

        Ok(HeldWorkout::open_among(unfinished))
    }

    // The one begun last. A set they just deleted keeps it open until the deletion lands, as it does for the account.
    pub fn open_among(workouts: Vec<HeldWorkout>) -> Option<HeldWorkout> {
        let open = workouts.into_iter().filter(|held| !held.is_over());

        open.max_by(|left, right| left.workout().compare_start(right.workout()))
    }

    pub fn id(&self) -> &WorkoutId {
        self.workout().id()
    }

    pub fn now(&self) -> EpochMillis {
        self.now
    }

    // As it is drawn.
    pub fn workout(&self) -> &Workout {
        self.drawn.workout()
    }

    pub fn noted(&self) -> NotedWorkout {
        NotedWorkout::new(self.workout().clone(), self.drawn_sets.clone())
    }

    // What an act on it is held to.
    pub fn standing(&self) -> &StoredWorkout {
        &self.stored
    }

    // As it stands, with the sets that are drawn of it.
    pub fn drawn(&self) -> LoggedWorkout {
        NotedWorkout::new(self.stored.workout().clone(), self.drawn_sets.clone()).logged()
    }

    // As it stands, with every set that stands.
    pub fn logged(&self) -> LoggedWorkout {
        NotedWorkout::new(self.stored.workout().clone(), self.stored_sets.clone()).logged()
    }

    // The sets either view shows of it: one that was just deleted counts until its deletion lands.
    pub fn sets(&self) -> impl Iterator<Item = &LoggedSet> {
        self.drawn_sets.iter().chain(&self.stored_sets).map(NotedSet::set)
    }

    // With the finish the product gives it where nobody finished it in time.
    pub fn closed(&self) -> Workout {
        let logged = self.logged();

        match logged.stale_finish(self.now) {
            Some(finish) => logged.workout().clone().with_finish(finish),
            None => logged.workout().clone(),
        }
    }

    // Whether someone finished it, or it closed itself.
    pub fn is_over(&self) -> bool {
        self.logged().is_closed(self.now)
    }
}

#[cfg(test)]
mod tests {
    use product_gym::errors::RecordRef;
    use product_gym::ids::{MovementId, SetId};
    use product_gym::values::{HeldLoad, Reps};
    use sync_core::json::Json;

    use super::*;
    use crate::cases::{Case, CaseFile};
    use crate::catalogue::{Catalogue, FormerNames};
    use crate::errors::Refused;
    use crate::seeds::SeedList;
    use crate::workout::log::HeldLog;
    use crate::workout::sets::SetBook;

    // A workout that is over and one that is open, with a set each, and one that was deleted from the second. The reps are those of the set in the first.
    fn gym(reps: &str) -> HeldGym {
        let record = |type_name: &str, id: &str, fields: &str| {
            let stamp = "1000:0:r_aaaaaaaaaaaa";
            let fields = fields.replace('@', stamp);
            format!(
                r#"{{"t":"{type_name}","id":"{id}","seq":1,"born":"{stamp}","life":["alive","{stamp}"],"f":{{{fields}}}}}"#
            )
        };
        let set = |workout: &str, reps: &str| {
            format!(
                r#""sessionId":["{workout}","@"],"exerciseId":["back-squat","@"],"weightKg":[80,"@"],{reps}"completedAt":[2000,"@"]"#
            )
        };
        let rows = [
            record(
                "session",
                "session1",
                r#""startedAt":[1000,"@"],"finishedAt":[3000,"@"]"#,
            ),
            record("set", "set00001", &set("session1", reps)),
            record("session", "session2", r#""startedAt":[4000,"@"]"#),
            record("set", "set00002", &set("session2", r#""reps":[5,"@"],"#)),
            record("set", "set00003", &set("session2", r#""reps":[5,"@"],"#))
                .replace("alive", "dead"),
        ];

        let rows = Json::parse(format!("[{}]", rows.join(",")).as_bytes()).unwrap();
        let file = CaseFile::new("[]");
        HeldGym::new(Case::view(file.registry(), rows.as_array().unwrap()), None)
    }

    #[test]
    fn a_set_nobody_can_read_stops_its_own_workout_and_no_other() {
        let gym = gym("");
        let now = EpochMillis::new(5000);
        let shown = |id: &str| {
            let held = HeldWorkout::shown(&gym, &WorkoutId::new(id).unwrap(), now);
            held.map(|held| held.unwrap().noted().sets().len())
        };

        let unreadable = Unreadable::new("set", "reps");
        assert_eq!(shown("session1"), Err(unreadable));
        assert_eq!(HeldLog::shown(&gym, now).unwrap_err(), unreadable);

        assert_eq!(shown("session2"), Ok(1));
        let open = HeldWorkout::open(&gym, now).unwrap().unwrap();
        assert_eq!(open.id().as_str(), "session2");
    }

    // Each of two phones may have begun one before it heard of the other's.
    #[test]
    fn of_two_workouts_that_are_open_a_person_is_in_the_one_begun_last() {
        let begun = |id: &str, at: u64| {
            let workout = Workout::new(WorkoutId::new(id).unwrap(), EpochMillis::new(at));
            HeldWorkout::new(
                StoredWorkout::new(workout, None),
                vec![],
                EpochMillis::new(5000),
            )
        };

        let open = HeldWorkout::open_among(vec![
            begun("session2", 2000),
            begun("session3", 3000),
            begun("session1", 1000),
        ]);

        assert_eq!(open.unwrap().id().as_str(), "session3");
    }

    #[test]
    fn a_set_is_written_over_none_of_another_workout_and_none_that_was_deleted() {
        let gym = gym(r#""reps":[5,"@"],"#);
        let now = EpochMillis::new(5000);
        let open = HeldWorkout::open(&gym, now).unwrap().unwrap();
        let seeds = SeedList::seeds();
        let catalogue = Catalogue::new(&seeds, vec![], vec![], &FormerNames::new(None));
        let logged = |id: &str| {
            let set = LoggedSet::new(
                SetId::new(id).unwrap(),
                open.id().clone(),
                MovementId::new("back-squat").unwrap(),
                HeldLoad::new(80.0).unwrap(),
                Reps::new(5).unwrap(),
                now,
            );
            let book = SetBook::new(&open, &catalogue, gym.drawn());
            book.log(&NotedSet::new(set, String::new())).map(|_| "written")
        };

        let taken = |id: &str| Err(Refused::Taken(RecordRef::Set(SetId::new(id).unwrap())));
        assert_eq!(logged("set00001"), taken("set00001"));
        assert_eq!(logged("set00003"), taken("set00003"));
        assert_eq!(logged("set00004"), Ok("written"));
    }
}
