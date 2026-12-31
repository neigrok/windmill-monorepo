from mistakes import Cargo, Gradle, Mistake

GYM = Gradle(":gym:testDebugUnitTest", minutes=3)
COACH = Gradle(":coach:testDebugUnitTest")
APP = Gradle(":app:testProbeUnitTest", minutes=8)
RUST = Cargo("-p device_gym --lib", "packages/device")

G = "apps/android/gym/src/main/kotlin/works/windmill/gym/"
C = "apps/android/coach/src/main/kotlin/works/windmill/coach/"

ROOM, LEDGER, PAGE, WORDS = G + "workout/WorkoutRoom.kt", G + "workout/Ledger.kt", G + "workout/WorkoutPage.kt", G + "workout/SetWords.kt"
PAGES, EDIT, LIST = G + "workout/WorkoutPages.kt", G + "workout/EditSets.kt", G + "workout/WorkoutList.kt"
GYMROOM, LOG, TARGETS = G + "GymRoom.kt", G + "log/LogRoom.kt", G + "routines/TargetRows.kt"
EDITOR, FORM = G + "routines/RoutineEditor.kt", G + "routines/MovementForm.kt"
REFUSED = "packages/device/crates/gym/src/not_taken/workouts.rs"

NOTE = GYM.only("WorkoutTest.a set's note is told on its row until it is cleared, and the set that waits stays whole in sight")
KEYBOARD = GYM.only("WorkoutTest.a tap on the sets first puts the keyboard away, and only then opens one")
DOTS = GYM.only("WorkoutTest.a tap at either side of the dots turns the page there, one on the clock does not, and TalkBack's swipe does")
SPOKEN = GYM.only("WorkoutTest.TalkBack says what a tap on a set opens, which movement is in front, and that a hidden workout goes on")
BEGUN = GYM.only("WorkoutTest.a movement that was begun in the picker is there again until the picker closes, and leaving it asks nothing")
LAST = GYM.only("WorkoutTest.an open target shows the last lift, and its reps begin there")
ELSEWHERE = GYM.only("WorkoutTest.a set logged outside the app is told in Edit sets at once, and what was changed there stays")
REMOVED = GYM.only("WorkoutTest.a movement leaves the workout from Edit sets only after the question")
LEADS = GYM.only("LogTest.Done on a receipt leads to its workout in the log, which nobody calls gone while the log is being read")
SYNCING = GYM.only("LogTest.a log with nothing in it is called empty only once all of it is here")
ASKED = GYM.only("CoachTest.Coach on a receipt is asked about the workout at once, after its plan was saved if that was wanted")
TYPED = GYM.only("CoachTest.what was typed for Coach before is not lost to a question that is brought, and nothing is sent")
FIRST = GYM.only("CoachTest.whoever trains for the first time can have Coach build a routine from a program on paper")
UNNAMED = GYM.only("GymRoomTest.a new routine without a name is asked for one at Save, and what was built stays")
OPENS = GYM.only("GymRoomTest.a routine is made with a movement of one's own")
BROUGHT = COACH.only("BroughtWordsTest.words that are brought are sent once into an empty field, and stand above what a person has typed there")
CODE = GYM.only("NotTakenTest.the account's own code stands beside the day of a workout for which there are no other words")

MISTAKES = [
    Mistake("a note is not spoken", ((WORDS, "beside, note.ifEmpty { null })", "beside)"),), NOTE, (GYM,)),
    Mistake("a note that grows pushes the waiting set out", ((LEDGER, "LaunchedEffect(current, notes, height)", "LaunchedEffect(current, height)"),), NOTE, (GYM,)),
    Mistake("a tap while typing opens the set too", ((PAGE, "            tap.consume()\n", ""),), KEYBOARD, (GYM,)),
    Mistake("a tap while typing leaves the keyboard", ((PAGE, "            focus.clearFocus()\n        }\n    }\n\n    val sets", "        }\n    }\n\n    val sets"),), KEYBOARD, (GYM,)),
    Mistake("the dots turn the wrong way", ((PAGE, "tap.x < size.width / 2", "tap.x > size.width / 2"),), DOTS, (GYM,)),
    Mistake("TalkBack's swipe stays where it is", ((PAGE, "floor(wanted) else ceil(wanted)", "ceil(wanted) else floor(wanted)"),), DOTS, (GYM,)),
    Mistake("a logged set says Edit sets", ((LEDGER, "opens = stringResource(R.string.fix_set)", "opens = stringResource(R.string.edit_sets)"),), SPOKEN, (GYM,)),
    Mistake("no movement is said to be in front", ((LIST, "selected = isInFront", "selected = false"),), SPOKEN, (GYM,)),
    Mistake("a hidden workout says its name alone", ((ROOM, "Modifier.weight(1f).padding(horizontal = Space.line).semantics { contentDescription = says }", "Modifier.weight(1f).padding(horizontal = Space.line)"),), SPOKEN, (GYM,)),
    Mistake("what was begun outlives its picker", ((PAGES, "open = open.copy(picking = null, begun = null)", "open = open.copy(picking = null)"),), BEGUN, (GYM,)),
    Mistake("what was begun is forgotten at once", ((PAGES, "open.form?.takeIf { it.isAdding } ?: open.begun", "null"),), BEGUN, (GYM,)),
    Mistake("leaving what was begun asks", ((FORM, "draft.isChanged && !stays", "draft.isChanged"),), BEGUN, (GYM,)),
    Mistake("the last load is not shown", ((TARGETS, "lastKg = last?.loadKg,", "lastKg = null,"),), LAST, (GYM,)),
    Mistake("reps begin at one", ((TARGETS, "if (target.reps == null && last != null) last.reps else reps + 1", "reps + 1"),), LAST, (GYM,)),
    Mistake("a set logged elsewhere is not told", ((ROOM, "?.mayChange == false }", "?.mayChange == null }"),), ELSEWHERE, (GYM,)),
    Mistake("Remove in Edit sets asks nothing", ((EDIT, "onTap = { asksToRemove = true },", "onTap = acts.onRemove,"),), REMOVED, (GYM,)),
    Mistake("Done leaves the tab as it was", ((GYMROOM, "                        logPages.openWorkout(workout)\n", ""),), LEADS, (GYM,)),
    Mistake("a workout is called gone while the log is read", ((LOG, "read.copy(isNewest = last.log === log)", "read.copy(isNewest = true)"),), LEADS, (GYM,)),
    Mistake("the log's line comes back after it was closed", ((LOG, "        place.pages.knowWait(true)\n", ""),), SYNCING, (GYM,)),
    Mistake("Coach on a receipt forgets the plan", ((ROOM, "if (savesFirst) work.perform(Act.SaveToRoutine(way), id) else place.leaveReceipt(id, way)", "if (savesFirst && way == AfterReceipt.Log) work.perform(Act.SaveToRoutine(way), id) else place.leaveReceipt(id, way)"),), ASKED, (GYM,)),
    Mistake("a saved plan leads nowhere", ((ROOM, "                if (answer.act is Act.SaveToRoutine) place.onReceipt(outcome.workout, answer.act.leadsTo)\n", ""),), ASKED, (GYM,)),
    Mistake("a question is sent over the person's own", ((C + "CoachFoot.kt", "brought.areAsked && question.isEmpty", "brought.areAsked"),), BROUGHT, (COACH, GYM)),
    Mistake("a question is brought and never sent", ((C + "CoachFoot.kt", "brought.areAsked && question.isEmpty", "false"),), BROUGHT, (COACH, GYM)),
    Mistake("a question is brought again and again", ((C + "CoachFoot.kt", "copy(brought = null, wantsKeyboard = !isAsked)", "copy(wantsKeyboard = !isAsked)"),), BROUGHT, (COACH,)),
    Mistake("the person's own words are replaced", ((C + "field/TypedQuestion.kt", 'if (typed.isBlank()) brought else "$brought\\n$typed"', "brought"),), TYPED, (COACH, GYM)),
    Mistake("a written program is offered to everybody", ((ROOM, "program.isWhole && program.routines.isEmpty() && program.movements.all { program.lastSet(it.id) == null }", "program.isWhole"),), FIRST, (GYM,),),
    Mistake("a written program covers the workout's bar", ((ROOM, "        pages.closePicker()\n        hide()\n", "        pages.closePicker()\n"),), FIRST, (GYM,)),
    Mistake("a routine without a name is not asked for one", ((EDITOR, "            asksForName = true\n", ""),), UNNAMED, (GYM,)),
    Mistake("the name is asked for after it was typed", ((EDITOR, "                        if (it != now.name) asksForName = false\n", ""),), UNNAMED, (GYM,)),
    Mistake("a saved routine closes to the list", ((G + "routines/RoutinePages.kt", "open = OpenPages(routine = saved.id)", "open = OpenPages()"),), OPENS, (GYM,)),
    Mistake("the service's code is not shown", ((G + "nottaken/NotTakenPage.kt", "listOfNotNull(dates.full(day), code)", "listOfNotNull(dates.full(day))"),), CODE, (GYM,)),
    Mistake("the service's code is lost in the app", (("apps/android/app/src/main/kotlin/works/windmill/app/StoredNotTaken.kt", "WhyNotTaken.Other(why.code)", "WhyNotTaken.Other(null)"),), APP.only("GymKeeperTest"), (APP,)),
    Mistake("the service's code is lost in the library", ((REFUSED, "code: refusal.code().to_owned()", "code: String::new()"),), RUST.only("not_taken::cases::"), (RUST,)),
]

CLOSED = GYM.only("OpenPagesTest.the log closes likewise, shows as much of itself as before, and says nothing again that was closed")
FINISHED = GYM.only("WorkoutTest.a finished workout leaves its receipt, and its plan goes to the routine only if asked to")
FIXED = GYM.only("WorkoutTest.a logged set is put right with a note, and one that was changed is not left without a question")
WEIGHED = GYM.only("LogTest.a weigh-in is made for a day, put right and deleted")

MISTAKES += [
    Mistake("the dots' sides reach over the clocks", ((PAGE, "            .wrapContentWidth()\n", ""),), DOTS, (GYM,)),
    Mistake("the tile brings back the log's closed line", ((G + "log/LogPages.kt", "OpenLog(pages = open.pages, isWaitKnown = open.isWaitKnown)", "OpenLog(pages = open.pages)"),), CLOSED, (GYM,)),
    Mistake("a receipt is felt again after Android ended the app", ((G + "workout/ReceiptPage.kt", "var hasArrived by rememberSaveable { mutableStateOf(false) }", "var hasArrived by remember { mutableStateOf(false) }"),), FINISHED, (GYM,)),
    Mistake("a workout's end is felt twice", ((ROOM, "this is Act.Log || this is Act.Fix", "this is Act.Log || this == Act.Finish || this is Act.Fix"),), FINISHED, (GYM,)),
    Mistake("a set put right in the workout is not felt", ((ROOM, "this is Act.Log || this is Act.Fix", "this is Act.Log"),), FIXED, (GYM,)),
    Mistake("a turned page is not felt", ((ROOM, "        if (movement != open.movement) touch.step()\n", ""),), DOTS, (GYM,)),
    Mistake("a weigh-in is not felt", ((LOG, "this is LogAct.Weigh || this is LogAct.Fix", "this is LogAct.Fix"),), WEIGHED, (GYM,)),
    Mistake("a saved routine is not felt", ((GYMROOM, "                touch.done()\n", ""),), OPENS, (GYM,)),
]
