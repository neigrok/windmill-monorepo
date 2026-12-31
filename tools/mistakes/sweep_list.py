from mistakes import Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=5)
DESIGN = Gradle(":design:testDebugUnitTest")
GYM = Gradle(":gym:testDebugUnitTest", minutes=3)
JOURNAL = Gradle(":journal:testDebugUnitTest", minutes=2)
ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=3)
SHELL = Gradle(":shell:testDebugUnitTest", minutes=2)

HERE = "apps/android/"
WALK = HERE + "app/src/main/kotlin/works/windmill/app/account/AppleWalkKeeper.kt"
STORED = HERE + "app/src/main/kotlin/works/windmill/app/StoredRoadmap.kt"
SHEET = HERE + "design/src/main/kotlin/works/windmill/design/over/BottomSheet.kt"
WORKOUT = HERE + "gym/src/main/kotlin/works/windmill/gym/workout/"
ECHOES = HERE + "journal/src/main/kotlin/works/windmill/journal/EchoCount.kt"
ROOM = HERE + "roadmap/src/main/kotlin/works/windmill/roadmap/"
BLOCKED = HERE + "shell/src/main/kotlin/works/windmill/shell/BlockedPeoplePage.kt"

MISTAKES = [
    Mistake(
        "Apple's stops are compared by what they say",
        ((WALK, "    class Waits(", "    data class Waits("), (WALK, "    class Over(", "    data class Over(")),
        APP.only("SignInTest"),
        (APP,),
    ),
    Mistake(
        "whoever waits at Apple's page is taken for nobody",
        ((WALK, "        if (ended != null) stop = null\n", "        stop = null\n"),),
        APP.only("AppleWalkKeeperTest", "SignInTest"),
        (APP,),
    ),
    Mistake(
        "yesterday comes from the store as earlier",
        ((STORED, "ActivityDayName.YESTERDAY -> DayName.Yesterday", "ActivityDayName.YESTERDAY -> DayName.Earlier"),),
        APP.only("RoadmapKeeperTest"),
        (APP,),
    ),
    Mistake(
        "a sheet that is opened again while it goes down stays there",
        ((SHEET, " else if (state.hasExpandedState) state.show()", ""),),
        DESIGN.only("BottomSheetTest"),
        (DESIGN, ROADMAP),
    ),
    Mistake(
        "a workout's answers are compared by what they say",
        ((WORKOUT + "WorkoutWork.kt", "    class Answer(", "    data class Answer("),),
        GYM.only("WorkoutTest"),
        (GYM,),
    ),
    Mistake(
        "a movement lies as the finger left it, whatever was written",
        ((WORKOUT + "WorkoutList.kt", "SideEffect { order = kept }", "SideEffect { }"),),
        GYM.only("WorkoutTest"),
        (GYM,),
    ),
    Mistake(
        "the store's order comes under a finger that holds a movement",
        ((WORKOUT + "WorkoutList.kt", "if (!isBusy && dragging.held == null) SideEffect", "if (!isBusy) SideEffect"),),
        GYM.only("WorkoutTest"),
        (GYM,),
    ),
    Mistake(
        "echoes are seen while the app is away",
        ((ECHOES, "    if (isNew) WhileInFront {\n", "    if (isNew) androidx.compose.runtime.LaunchedEffect(Unit) {\n"),),
        JOURNAL.only("EchoSheetTest"),
        (JOURNAL,),
    ),
    Mistake(
        "the echoes' three seconds begin anew as somebody comes back",
        ((ECHOES, "        while (stoodInFront < StandsBrighter) {\n", "        stoodInFront = Duration.ZERO\n        while (stoodInFront < StandsBrighter) {\n"),),
        JOURNAL.only("EchoSheetTest"),
        (JOURNAL,),
    ),
    Mistake(
        "a copy's time runs out while its person is away",
        ((ROOM + "cover/LinkedRoadmap.kt", "lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {", "run {"),),
        ROADMAP.only("LinkedRoadmapTest"),
        (ROADMAP,),
    ),
    Mistake(
        "copies are compared by what they say",
        ((ROOM + "kept/SharedRoadmaps.kt", "\nclass Fork(", "\ndata class Fork("),),
        ROADMAP.only("LinkedRoadmapTest", "PastedLinkTest"),
        (ROADMAP,),
    ),
    Mistake(
        "a second press asks for a copy that is on its way",
        ((ROOM + "kept/RoadmapWork.kt", "        if (last?.copyId == copyId && last.end == null) return\n", ""),),
        ROADMAP.only("LinkedRoadmapTest", "PastedLinkTest"),
        (ROADMAP,),
    ),
    Mistake(
        "a second failure under the link is the same line",
        ((ROOM + "sharing/PastedLink.kt", "key(trouble) {", "run {"),),
        ROADMAP.only("PastedLinkTest"),
        (ROADMAP,),
    ),
    Mistake(
        "a new step is closed without its question",
        ((ROOM + "steps/NewStepSheet.kt", "            !latest.asksBeforeClosing\n", "            true\n"),),
        ROADMAP.only("RoadmapRoomTest"),
        (ROADMAP,),
    ),
    Mistake(
        "Save can be pressed on a line that is no address",
        ((ROOM + "steps/StepLinks.kt", "(standing != null || isAddress) && !isSaving", "!isSaving"),),
        ROADMAP.only("StepScreenTest"),
        (ROADMAP,),
    ),
    Mistake(
        "those who did not come are asked for once",
        (
            (BLOCKED, "    LifecycleStartEffect(wantsMore, people.size) {\n", "    androidx.compose.runtime.LaunchedEffect(wantsMore, people.size) {\n"),
            (BLOCKED, "        if (wantsMore) blocked.onMore()\n        onStopOrDispose { }\n", "        if (wantsMore) blocked.onMore()\n"),
        ),
        APP.only("BlockedPeopleTest"),
        (APP, SHELL),
    ),
]
