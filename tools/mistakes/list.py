from mistakes import Cargo, Mistake

GYM = Cargo("-p device_gym", "packages/device", minutes=3)
SYNCING = Cargo("-p device_testing --test syncing", "packages/device", minutes=5)
JOURNAL = Cargo("-p device_journal", "packages/device", minutes=2)
REPLICA = Cargo("-p sync_replica --lib", "packages/sync", minutes=2)
KEPT = Cargo("-p sync_replica_sqlite --lib", "packages/sync", minutes=3)

HELD = "packages/device/crates/gym/src/workout/held_workout.rs"
LOG = "packages/device/crates/gym/src/workout/log.rs"
SETS = "packages/device/crates/gym/src/workout/sets.rs"
RECORDS = "packages/device/crates/gym/src/records.rs"
NOT_TAKEN = "packages/device/crates/gym/src/not_taken/acts.rs"
KEPT_VIEW = "packages/sync/crates/replica/src/queries/kept_view.rs"

CASES = GYM.only("workout::")
PICTURE = SYNCING.only("first_picture::")
ERASED = KEPT.only("kept_views::")


def held(name: str, now: str, then: str, named=CASES, whole=(GYM, SYNCING), harmless=None) -> Mistake:
    return Mistake(name, ((HELD, now, then),), named, whole, harmless)


MISTAKES = [
    held("a workout is held without what still may be undone", "            Some(stored) => held.with_stored(find(stored)?, stored.sets(id)?),\n", "            Some(_) => held,\n", PICTURE),
    held("the sets that stand are those that are drawn", "held.with_stored(find(stored)?, stored.sets(id)?)", "held.with_stored(find(stored)?, gym.drawn().sets(id)?)", PICTURE),
    held("the workout that stands is the one that is drawn", "held.with_stored(find(stored)?, stored.sets(id)?)", "held.with_stored(None, stored.sets(id)?)", PICTURE),
    held("the workout begun first is the open one", "open.max_by(", "open.min_by("),
    held("one that is over is the open one", ".filter(|held| !held.is_over())", ".filter(|held| held.workout().is_open())"),
    held("a set just deleted counts no more for whether a workout is over", "NotedWorkout::new(self.workout().clone(), self.stored_sets.clone());", "NotedWorkout::new(self.workout().clone(), self.drawn_sets.clone());"),
    held("whether a workout is over is asked of the one that stands", "NotedWorkout::new(self.workout().clone(), self.stored_sets.clone());", "NotedWorkout::new(self.stored.workout().clone(), self.stored_sets.clone());"),
    held("a workout is drawn with sets that were just deleted", "self.stored.workout().clone(), self.drawn_sets.clone()", "self.stored.workout().clone(), self.stored_sets.clone()"),
    held("a workout stands without a set that may still be undone", "NotedWorkout::new(self.stored.workout().clone(), self.stored_sets.clone())", "NotedWorkout::new(self.stored.workout().clone(), self.drawn_sets.clone())"),
    held("a set just deleted takes up no number", "self.drawn_sets.iter().chain(&self.stored_sets)", "self.drawn_sets.iter()"),
    held("a set just logged takes up no number", "self.drawn_sets.iter().chain(&self.stored_sets)", "self.stored_sets.iter()"),
    held("a workout nobody finished does not close itself", "            Some(finish) => logged.workout().clone().with_finish(finish),\n", "            Some(_) => logged.workout().clone(),\n"),
    Mistake("a set that is gone counts for its workout", ((RECORDS, "shown.name().type_name() == GymScope::SET && shown.is_visible();", "shown.name().type_name() == GymScope::SET;"),), PICTURE, (GYM, SYNCING)),
    Mistake("a workout is held with the sets of every other", ((RECORDS, "            if stored.value(\"sessionId\").and_then(Json::as_str) != Some(workout.as_str()) {\n                continue;\n            }\n", ""),), CASES, (GYM, SYNCING)),
    Mistake("a set is written over one of another workout", ((SETS, "if under_its_id.is_some_and(Record::is_visible)", "if under_its_id.is_some_and(Record::is_visible) && self.workout.sets().any(|held| held.id() == set.id())"),), CASES, (GYM, SYNCING)),
    Mistake("the id of a set that is gone is taken", ((SETS, "under_its_id.is_some_and(Record::is_visible)", "under_its_id.is_some()"),), CASES, (GYM, SYNCING)),
    Mistake("a workout of the whole log is held without what may be undone", ((LOG, "            Some(stored) => held.with_stored(stored.find(id).cloned(), stored.sets(id).to_vec()),\n", "            Some(_) => held,\n"),), PICTURE, (GYM, SYNCING)),
    Mistake("the picture loses the sets of its workouts", ((LOG, "self.drawn.sets.remove(workout.id()).unwrap_or_default()", "Vec::new()"),), PICTURE, (GYM, SYNCING)),
    Mistake("the picture shows a workout nobody finished as still open", ((LOG, "drawn.map(|held| self.closed(&held.workout)).collect();\n\n        let noted", "drawn.map(|held| held.workout.clone()).collect();\n\n        let noted"),), PICTURE, (GYM, SYNCING)),
    Mistake("a workout that somebody finished is finished anew by its sets", ((LOG, "        if !workout.is_open() {\n            return workout.clone();\n        }\n\n        match self.stored()", "        match self.stored()"),), PICTURE, (GYM, SYNCING), "the product's rule gives a workout that is finished no other finish"),
    Mistake("a set for a workout that was not taken is held to no set of it", ((NOT_TAKEN, "HeldWorkout::new(beginning, not_taken.held().sets().to_vec(), log.now())", "HeldWorkout::new(beginning, Vec::new(), log.now())"),), GYM.only("not_taken::"), (GYM, SYNCING)),
    Mistake("what a decision erased stays in the kept view", ((KEPT_VIEW, "let view = Arc::unwrap_or_clone(self.view).without(&here);", "let view = Arc::unwrap_or_clone(self.view);"),), ERASED, (REPLICA, KEPT, JOURNAL)),
    Mistake("the kept view outlives its person", ((KEPT_VIEW, "        if decided.replaces_active_replica() {\n            return None;\n        }\n", ""),), ERASED, (REPLICA, KEPT, JOURNAL)),
    Mistake("what moved a turn ago is read no more", ((KEPT_VIEW, "let moved = &self.moved | &here;", "let moved = here.clone();"),), ERASED, (REPLICA, KEPT, JOURNAL)),
]
