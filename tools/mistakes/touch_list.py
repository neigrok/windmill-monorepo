from mistakes import Gradle, Mistake

GYM = Gradle(":gym:testDebugUnitTest", minutes=3)
ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=3)

HERE = "apps/android/"
TOUCH = HERE + "design/src/main/kotlin/works/windmill/design/acts/Touch.kt"
WORKOUT = HERE + "gym/src/main/kotlin/works/windmill/gym/workout/"
CHART = HERE + "gym/src/main/kotlin/works/windmill/gym/log/DatedChart.kt"
DRAG = HERE + "gym/src/main/kotlin/works/windmill/gym/routines/Dragging.kt"
ROOM = HERE + "roadmap/src/main/kotlin/works/windmill/roadmap/"

LIVES = GYM.only("WorkoutTest")
LOG = GYM.only("LogTest")
GRAPH = ROADMAP.only("GraphPageTest")

MISTAKES = [
    Mistake("what is done feels like a notch", ((TOUCH, "HapticFeedbackType.Confirm", "HapticFeedbackType.SegmentTick"),), LIVES, (GYM, ROADMAP)),
    Mistake("what is refused feels as if it were done", ((TOUCH, "HapticFeedbackType.Reject", "HapticFeedbackType.Confirm"),), GRAPH, (ROADMAP,)),
    Mistake("a notch feels like a held finger", ((TOUCH, "HapticFeedbackType.SegmentTick", "HapticFeedbackType.LongPress"),), LOG, (GYM, ROADMAP)),
    Mistake("the end of a rest feels like a set logged", ((TOUCH, "HapticFeedbackType.ContextClick", "HapticFeedbackType.Confirm"),), LIVES, (GYM,)),
    Mistake("the question before a deletion feels as if it were done", ((TOUCH, "HapticFeedbackType.LongPress", "HapticFeedbackType.Confirm"),), GRAPH, (ROADMAP,)),
    Mistake("a logged set is not felt", ((WORKOUT + "WorkoutRoom.kt", "                if (answer.act.isFelt) touch.done()\n", ""),), LIVES, (GYM,)),
    Mistake("every act of a workout is felt", ((WORKOUT + "WorkoutRoom.kt", "if (answer.act.isFelt) touch.done()", "touch.done()"),), LIVES, (GYM,)),
    Mistake("a key of the rack is felt twice", ((WORKOUT + "Rack.kt", "            touch.step()\n            onTap()\n", "            touch.step()\n            touch.step()\n            onTap()\n"),), LIVES, (GYM,)),
    Mistake("the reps' keys are not felt", ((WORKOUT + "Rack.kt", "        touch.step()\n        onReps(next)\n", "        onReps(next)\n"),), LIVES, (GYM,)),
    Mistake("a dragged movement passes another unfelt", ((DRAG, "                touch.step()\n", ""),), LIVES, (GYM,)),
    Mistake("the chart is not felt", ((CHART, "            touch.step()\n", ""),), LOG, (GYM,)),
    Mistake("a step found on the Graph is not felt", ((ROOM + "graph/GraphPage.kt", "            if (step != null) touch.step()\n", ""),), GRAPH, (ROADMAP,)),
    Mistake("a tap on the Graph's empty ground is felt", ((ROOM + "graph/GraphPage.kt", "if (step != null) touch.step()", "touch.step()"),), GRAPH, (ROADMAP,)),
    Mistake("words that say no are not felt", ((ROOM + "RoomPage.kt", "        touch.refused()\n", ""),), GRAPH, (ROADMAP,)),
    Mistake("a deletion asks unfelt", ((ROOM + "deleting/DeletionQuestion.kt", "    LaunchedEffect(deletion) { touch.rises() }\n", ""),), GRAPH, (ROADMAP,)),
]
