from mistakes import Cargo, Gradle, Mistake

DEVICE = Cargo("-p device_testing --test syncing", "packages/device", minutes=2)
GYM = Cargo("-p device_gym --lib", "packages/device")
APP = Gradle(":app:testProbeUnitTest", minutes=4)
ROOM = Gradle(":gym:testDebugUnitTest", minutes=5)

PICTURE = "packages/device/crates/gym/src/picture.rs"
RECORDS = "packages/device/crates/gym/src/records.rs"
OPEN = "packages/device/crates/gym/src/workout/open.rs"
CALLS = "packages/device/crates/app/src/gym.rs"
BINDING = "packages/device/crates/android/src/gym.rs"
NEWEST = "apps/android/app/src/main/kotlin/works/windmill/app/NewestGym.kt"
KEEPER = "apps/android/app/src/main/kotlin/works/windmill/app/GymKeeper.kt"
STORED = "apps/android/app/src/main/kotlin/works/windmill/app/StoredGym.kt"
PICKER = "apps/android/gym/src/main/kotlin/works/windmill/gym/routines/MovementPicker.kt"
EDITOR = "apps/android/gym/src/main/kotlin/works/windmill/gym/routines/RoutineEditor.kt"
RACK = "apps/android/gym/src/main/kotlin/works/windmill/gym/workout/WorkoutRoom.kt"

BOTH_SAY = DEVICE.only("first_picture::the_first_picture_says_nothing_that_the_whole_denies")
LONG_AGO = DEVICE.only("first_picture::a_movement_that_was_last_lifted_long_ago_is_told_by_the_whole")
STANDS = APP.only("FirstOfGymTest.the open workout stands with its last time before the log is read, which is awaited and not called empty")
LANDS = APP.only("FirstOfGymTest.a set that is logged before the rest is read lands once, and stands before the person with it")
ASKED_AGAIN = APP.only("FirstOfGymTest.a rest that cannot be read is told as a log that cannot, and comes when a person asks again")
BEFORE_A_WRITE = APP.only("GymKeeperTest.a gym that was read before a write is not shown after it")
MOVEMENTS = ROOM.only("GymRoomTest.the movements to choose from come with what the log tells of them, and nothing is said or announced before")
HISTORY = ROOM.only("GymRoomTest.the history of a routine and the way to delete it come together, so that nothing moves under a finger")
NOT_WHOLE = ROOM.only("GymRoomTest.beside a log that is not whole every movement can be picked, without a last set, and a routine can be deleted")
ON_PAPER = ROOM.only("CoachTest.whoever trains for the first time can have Coach build a routine from a program on paper")


def planted(name, file, now, then, named):
    return Mistake(name, ((file, now, then),), named, (DEVICE, GYM))


def in_the_app(name, file, now, then, named):
    return Mistake(name, ((file, now, then),), named, (APP,))


def in_the_room(name, file, now, then, named):
    return Mistake(name, ((file, now, then),), named, (ROOM,))


READ_NEXT = "                LogReach.NotReadYet -> Unit\n                LogReach.NotWhole, LogReach.Whole -> {"
READ_ALREADY = "                LogReach.NotReadYet, LogReach.NotWhole, LogReach.Whole -> {"

MISTAKES = [
    # What the part reads, and when it is enough.
    planted("a refusal that is held is not asked after", PICTURE, "Ok(undoable.offers().is_empty() && refusals.all().is_empty())", "let _ = refusals;\n        Ok(undoable.offers().is_empty())", BOTH_SAY),
    planted("the oldest workout is taken for the newest", PICTURE, "right.compare_start(left)", "left.compare_start(right)", BOTH_SAY),
    planted("a workout nobody finished is read without its sets", PICTURE, "for stored in &unfinished {", "for stored in unfinished.iter().take(0) {", BOTH_SAY),
    planted("a workout that closed by itself is no training", PICTURE, "ended.filter(|workout| !workout.is_open()).collect()", "ended.filter(|workout| workout.is_open()).collect()", BOTH_SAY),
    planted("the finished workouts are no trainings", PICTURE, "over.extend(finished.iter().map(StoredWorkout::workout).cloned());", "over.extend(finished.iter().take(0).map(StoredWorkout::workout).cloned());", BOTH_SAY),
    planted("a last time is told while more is still to come", PICTURE, "Some(open) if is_whole => GymPicture::fetch_latest(store, open, &over)?,", "Some(open) if is_whole || !over.is_empty() => GymPicture::fetch_latest(store, open, &over)?,", BOTH_SAY),
    planted("the open workout stands without its last times", PICTURE, "Ok(open.map(|open| open.with_last_times(&latest)))", "Ok(open)", BOTH_SAY),
    planted("the last sets of the open workout are left out", PICTURE, "last_sets: LastSet::all(&logged),", "last_sets: LastSet::all(&logged[..0]),", BOTH_SAY),
    planted("a part that lacks a last time is told all the same", PICTURE, "                return Ok(None);\n            }\n\n            let sets", "                return Ok(Some(latest));\n            }\n\n            let sets", LONG_AGO),
    planted("the search for the last times ends one workout early", PICTURE, "latest.len() == GymPicture::MOST_LATEST", "latest.len() + 1 == GymPicture::MOST_LATEST", LONG_AGO),
    planted("a movement counts as found in a workout that lacks it", PICTURE, "missing.retain(|movement| !sets.iter()", "missing.retain(|movement| sets.iter()", BOTH_SAY),
    planted("more to come is not told", PICTURE, "            not_taken: NotTakenWorkouts::default(),\n            is_whole,\n        }))", "            not_taken: NotTakenWorkouts::default(),\n            is_whole: true,\n        }))", BOTH_SAY),
    planted("a log of which more is to come is called whole", PICTURE, "PictureLog::Read(Ok(logbook)) if logbook.is_whole() => LogReach::Whole,", "PictureLog::Read(Ok(_)) => LogReach::Whole,", BOTH_SAY),
    planted("a log that was not read says nothing of the last trainings", PICTURE, "Some(last_trainings.clone()),", "Some(last_trainings.clone()).filter(|_| false),", BOTH_SAY),
    planted("the sets of a workout are read as they were sent", RECORDS, "ReferringQuery::new(sets, \"sessionId\", workout, ViewKind::Drawn)?", "ReferringQuery::new(sets, \"sessionId\", workout, ViewKind::Stored)?", BOTH_SAY),
    planted("every movement has the same last time", OPEN, "last_time: LastTime::new(&movement.id, workouts),", "last_time: LastTime::new(&movement.id, &workouts[..workouts.len().min(1)]),", BOTH_SAY),

    # The way to the screen.
    in_the_app("the first is the whole", CALLS, "self.picture(Reading::First)", "self.picture(Reading::Whole)", STANDS),
    in_the_app("a log that was not read is called whole", BINDING, "LogReach::NotReadYet => LogReachOut::NotReadYet,", "LogReach::NotReadYet => LogReachOut::Whole,", STANDS),
    in_the_app("a log that is all here is told to lack something", STORED, "StoredReach.WHOLE -> LogReach.Whole", "StoredReach.WHOLE -> LogReach.NotWhole", STANDS),
    in_the_app("a log that is read next is called unread", NEWEST, "LogReach.NotReadYet -> AwaitedLog", "LogReach.NotReadYet -> UnreadLog", STANDS),
    in_the_app("a log that cannot be read is awaited for good", NEWEST, "if (!show(store.read())) moment = WithoutRest(first)", "show(store.read())", ASKED_AGAIN),
    in_the_app("the screens still wait for a log that cannot be read", NEWEST, "override val logReach = LogReach.NotWhole", "override val logReach = LogReach.NotReadYet", ASKED_AGAIN),
    in_the_app("nobody asks for the rest", KEEPER, "            newest.readRest()\n", "", STANDS),
    in_the_app("a person who asks again is told the first once more", NEWEST, "LogReach.NotReadYet -> show(store.readFirst())\n        LogReach.NotWhole, LogReach.Whole ->", "LogReach.NotReadYet, LogReach.NotWhole -> show(store.readFirst())\n        LogReach.Whole ->", ASKED_AGAIN),
    in_the_app("the rest is read beside a write", NEWEST, "suspend fun readRest(): Unit = using.withLock {", "suspend fun readRest(): Unit = run {", LANDS),
    in_the_app("a reading does not wait for a write", NEWEST, "suspend fun read(): Boolean = using.withLock { readNow() }", "suspend fun read(): Boolean = readNow()", BEFORE_A_WRITE),
    in_the_app("after a write the whole gives way to the first", NEWEST, "LogReach.NotWhole, LogReach.Whole -> show(store.read())", "LogReach.NotWhole, LogReach.Whole -> show(store.readFirst())", LANDS),

    # The screens.
    in_the_room("the movements come before the log can tell of them", PICKER, READ_NEXT, READ_ALREADY, MOVEMENTS),
    in_the_room("beside a log that is not whole a last set is told", PICKER, "LogReach.NotReadYet, LogReach.NotWhole -> null\n                    LogReach.Whole ->", "LogReach.NotReadYet -> null\n                    LogReach.NotWhole, LogReach.Whole ->", NOT_WHOLE),
    in_the_room("the way to delete stands where the history comes", EDITOR, READ_NEXT, READ_ALREADY, HISTORY),
    in_the_room("whoever may have trained is offered a first program", RACK, "LogReach.NotReadYet, LogReach.NotWhole -> false", "LogReach.NotReadYet -> true\n            LogReach.NotWhole -> false", ON_PAPER),
]
