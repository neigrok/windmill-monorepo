from mistakes import Cargo, Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=6)
ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=3)
ACCOUNT = Cargo("-p device_account --lib", "packages/device")
SYNCING = Cargo("-p device_testing --test syncing", "packages/device", minutes=4)

HERE = "apps/android/"
SHELL = HERE + "app/src/main/kotlin/works/windmill/app/"
R = HERE + "roadmap/src/main/kotlin/works/windmill/roadmap/"
FILE = "packages/device/crates/account/src/phone_file.rs"

KEEPER = APP.only("RoadmapKeeperTest")
ROOM = ROADMAP.only("RoadmapRoomTest")
GRAPH = ROADMAP.only("GraphPageTest")
INSIDE = ROADMAP.only("RoadmapsInsideTest")
COVER = ROADMAP.only("LinkedRoadmapTest")
STEP = ROADMAP.only("StepScreenTest")
DETAILS = ROADMAP.only("RoadmapDetailsTest")
WORK = ROADMAP.only("RoadmapWorkTest")

MISTAKES = [
    Mistake("the views that were left are not read at the start", ((SHELL + "RoadmapKeeper.kt", "if (moment == null) onGraph += shelf.onGraph()", ""),), KEEPER, (APP,)),
    Mistake("a view that was left is not written down", ((SHELL + "RoadmapKeeper.kt", "if (isTurned) scope.launch { shelf.leave(roadmap, isGraph) }", ""),), KEEPER, (APP,)),
    Mistake("another roadmap opens on the Board", ((R + "RoadmapPages.kt", "beneath = null, isGraph = isLeftOnGraph(roadmap))", "beneath = null)"),), GRAPH, (ROADMAP,)),
    Mistake("a roadmap inside another opens on the Board", ((R + "RoadmapPages.kt", "beneath = open, isGraph = isLeftOnGraph(roadmap))", "beneath = open)"),), INSIDE, (ROADMAP,)),
    Mistake("the roadmap that opens first opens on the Board", ((R + "RoadmapPages.kt", "open.copy(shown = roadmap, isGraph = isLeftOnGraph(roadmap))", "open.copy(shown = roadmap)"),), GRAPH, (ROADMAP,)),
    Mistake("a search does not count as a turn to the Board", ((R + "RoadmapPages.kt", "fun find(finding: Finding) = turn(open.copy(finding = finding, group = null, choice = null, isGraph = false))", "fun find(finding: Finding) { open = open.copy(finding = finding, group = null, choice = null, isGraph = false) }"),), GRAPH, (ROADMAP,)),
    Mistake("somebody else's roadmap is remembered too", ((R + "cover/LinkedRoadmap.kt", "rememberSaveable(saver = RoadmapPages.saver()) { RoadmapPages(OpenPages(link.roadmap, isGraph = true)) }", "rememberSaveable(saver = RoadmapPages.saver()) { RoadmapPages(OpenPages(link.roadmap, isGraph = true)) { room.work.store.views } }"),), COVER, (ROADMAP,)),
    Mistake("a link to one's own roadmap opens on the Board", ((R + "cover/LinkedRoadmap.kt", "OpenPages(roadmap, isGraph = isGraph, trail = trail)", "OpenPages(roadmap, trail = trail)"),), COVER, (ROADMAP,)),
    Mistake("a sign-out leaves the views", ((FILE, "            PhoneFile::ROADMAPS_ON_GRAPH,\n            PhoneFile::NOTICE_ASKED_IN,\n", "            PhoneFile::NOTICE_ASKED_IN,\n"),), ACCOUNT.only("phone_file"), (ACCOUNT, SYNCING)),
    Mistake("a roadmap that was turned back stays on its Graph", ((FILE, "        ids.retain(|kept| kept != id);\n", ""),), ACCOUNT.only("phone_file"), (ACCOUNT, SYNCING)),
    Mistake("a tick is felt at each tap", ((R + "board/StepActs.kt", "if (work.complete(roadmap.id, step, stands)) touch.done()", "work.complete(roadmap.id, step, stands)\n        touch.done()"),), GRAPH, (ROADMAP,)),
    Mistake("a second tap counts as a tick", ((R + "kept/RoadmapWork.kt", "if (step in settling) return false", "if (step in settling) return true"),), WORK, (ROADMAP,)),
    Mistake("a tick taken back too early is felt", ((R + "kept/RoadmapWork.kt", "step in takenBackAtOnce) return false", "step in takenBackAtOnce) return true"),), WORK, (ROADMAP,)),
    Mistake("a reset is not felt", ((R + "RoadmapRoom.kt", "RoadmapWork.Answer.Reset -> touch.done()", "RoadmapWork.Answer.Reset -> Unit"),), GRAPH, (ROADMAP,)),
    Mistake("nobody hears that the phone is offline", ((R + "board/BoardPage.kt", "if (room.sharing.isOffline)", "if (false)"),), ROOM, (ROADMAP,)),
    Mistake("the note of a private step is said to be the owner's", ((R + "steps/StepCard.kt", "if (page.link != null) item", "if (page.link == null) item"),), STEP, (ROADMAP,)),
    Mistake("a guide on this phone alone has readers", ((R + "guides/ShownGuide.kt", "if (isSignedIn) R.string.roadmap_guide_readers else null", "R.string.roadmap_guide_readers"),), DETAILS, (ROADMAP,)),
    Mistake("a kind that nothing wears has no steps yet", ((R + "board/BoardPage.kt", "R.string.no_steps_of_kind", "R.string.no_steps_yet"),), ROOM, (ROADMAP,)),
    Mistake("a plan without a name can be made", ((R + "lists/RoadmapDraft.kt", "plan != null && (title.isNotBlank() || plan.title != null)", "plan != null"),), ROOM, (ROADMAP,)),
    Mistake("the only step leads to what it could require", ((R + "steps/StepPlaces.kt", "onTap?.takeUnless { rests }?.let", "onTap?.let"),), STEP, (ROADMAP,)),
    Mistake("a copy is waited for a while", ((R + "cover/LinkedRoadmap.kt", "val arrived = snapshotFlow { now.roadmaps.root(made) }.filterNotNull().first()", "val arrived = kotlinx.coroutines.withTimeoutOrNull(15.seconds) { snapshotFlow { now.roadmaps.root(made) }.filterNotNull().first() } ?: return@repeatOnLifecycle"),), COVER, (ROADMAP,)),
    Mistake("the pages are let go while the room waits for its roadmaps", ((R + "RoadmapRoom.kt", """    // Held above every page, since a page that is replaced takes along what it holds.
    val views by rememberUpdatedState(roadmap?.work?.store?.views)
    val pages = rememberSaveable(saver = RoadmapPages.saver { views }) { RoadmapPages(start) { views } }

    if (roadmap == null) {
        Scaffold(topBar = { TopBar(lead = menu) }) { }
        return
    }
""", """    if (roadmap == null) {
        Scaffold(topBar = { TopBar(lead = menu) }) { }
        return
    }

    // Held above every page, since a page that is replaced takes along what it holds.
    val views by rememberUpdatedState(roadmap.work.store.views)
    val pages = rememberSaveable(saver = RoadmapPages.saver { views }) { RoadmapPages(start) { views } }
"""),), ROOM, (ROADMAP, APP)),
]
