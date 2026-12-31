from mistakes import Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=6)
GYM = Gradle(":gym:testDebugUnitTest", minutes=3)
ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=3)

HERE = "apps/android/"
SHELL = HERE + "app/src/main/kotlin/works/windmill/app/"
G = HERE + "gym/src/main/kotlin/works/windmill/gym/"

ROOMS = APP.only("RoomsAsLeftTest")
PAGES = GYM.only("OpenPagesTest")
LOG = GYM.only("LogTest")

MISTAKES = [
    Mistake("a room forgets what was open and typed", ((SHELL + "RoomsAsLeft.kt", "open.SaveableStateProvider(room.name) { read.LocalRetainedValuesStoreProvider(room.name, content) }", "read.LocalRetainedValuesStoreProvider(room.name, content)"),), ROOMS, (APP,)),
    Mistake("a room forgets what its pages had read", ((SHELL + "RoomsAsLeft.kt", "open.SaveableStateProvider(room.name) { read.LocalRetainedValuesStoreProvider(room.name, content) }", "open.SaveableStateProvider(room.name, content)"),), ROOMS, (APP,)),
    Mistake("both rooms share one place", ((SHELL + "RoomsAsLeft.kt", "read.LocalRetainedValuesStoreProvider(room.name, content)", "read.LocalRetainedValuesStoreProvider(0, content)"),), ROOMS, (APP,)),
    Mistake("a sign-out leaves the typed words", ((SHELL + "RoomsAsLeft.kt", "            open.removeState(room.name)\n", ""),), ROOMS, (APP,)),
    Mistake("a sign-out leaves what was read", ((SHELL + "RoomsAsLeft.kt", "            read.clearChild(room.name)\n", ""),), ROOMS, (APP,)),
    Mistake("nobody tells the rooms of a sign-out", ((SHELL + "Windmill.kt", "        rooms.forget()\n", ""),), ROOMS, (APP,)),
    Mistake("the Board is read anew at each return", ((HERE + "roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapRoom.kt", "val readings = retain {", "val readings = androidx.compose.runtime.remember {"),), ROOMS, (APP, ROADMAP)),
    Mistake("whatever weighs too much is handed over", ((SHELL + "MainActivity.kt", "if (parcel.dataSize() > MOST_KEPT) outState.clear()", ""),), ROOMS, (APP,)),
    Mistake("a phone that turns loses many words", ((SHELL + "MainActivity.kt", "if (!isChangingConfigurations) {", "run {"),), ROOMS, (APP,)),
    Mistake("nothing at all is handed over", ((SHELL + "MainActivity.kt", "> MOST_KEPT", "> 0"),), ROOMS, (APP,)),
    Mistake("the tile throws a half-typed routine away", ((G + "routines/RoutinePages.kt", "if (!open.holdsWords) closeAll()", "closeAll()"),), PAGES, (GYM,)),
    Mistake("a changed movement does not hold its page", ((G + "routines/RoutinePages.kt", "draft?.isChanged == true || form?.isChanged == true", "draft?.isChanged == true"),), PAGES, (GYM,)),
    Mistake("the tile throws a half-typed weight away", ((G + "log/LogPages.kt", " || weighIn?.isChanged == true", ""),), PAGES, (GYM,)),
    Mistake("the log forgets how much of it was shown", ((G + "log/LogPages.kt", "open = OpenLog(pages = open.pages)", "open = OpenLog()"),), PAGES, (GYM,)),
    Mistake("a set that is put right does not hold its page", ((G + "nottaken/NotTakenPages.kt", "(fix.isChanged || fix.set?.isChanged == true)", "fix.isChanged"),), PAGES, (GYM,)),
    Mistake("the tile leaves an untouched page in front", ((G + "GymRoom.kt", "                logPages.closePages()\n", ""),), LOG, (GYM,)),
    Mistake("the weigh-in is not in sight over the routines", ((G + "GymRoom.kt", " || logPages.open.weighIn != null", ""),), LOG, (GYM,)),
]
