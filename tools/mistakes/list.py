from mistakes import Cargo, Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=6)
ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=3)
DEVICE = Cargo("-p device_roadmap --lib", "packages/device")
SYNCING = Cargo("-p device_testing --test syncing", "packages/device", minutes=4)
GRAPHS = Cargo("-p product_roadmap", "packages/products")

HERE = "apps/android/"
R = HERE + "roadmap/src/main/kotlin/works/windmill/roadmap/"
D = "packages/device/crates/roadmap/src/"

FOOT = ROADMAP.only("LandedStepsTest")
ROOM = ROADMAP.only("RoadmapRoomTest")
KEEPER = APP.only("RoadmapKeeperTest")

MISTAKES = [
    Mistake("a delete that came after the link is told of", ((D + "landing.rs", "deleted < linked)", "deleted != linked)"),), DEVICE, (DEVICE, SYNCING)),
    Mistake("a link that still waits is told of", ((D + "landing.rs", "self.has_taken_link(link) && order.is_some_and", "order.is_some_and"),), DEVICE, (DEVICE, SYNCING)),
    Mistake("a step that follows nothing now is told of", ((D + "landed.rs", "        if followed.is_empty() {\n            return None;\n        }\n\n", ""),), DEVICE, (DEVICE, SYNCING)),
    Mistake("a step that came back and is gone again is told of", ((D + "landed.rs", "step.present() && !step.label().is_empty()", "!step.label().is_empty()"),), DEVICE, (DEVICE, SYNCING)),
    Mistake("another phone's step has a day on which it was made here", ((D + "landed.rs", "note.has_made(step.id()).then(|| step.created_at()).flatten()", "step.created_at()"),), DEVICE, (DEVICE, SYNCING)),
    Mistake("what was told of is told of again", ((D + "acts/clear_landing.rs", "note.clone().without(&silent).without(&self.told)", "note.clone().without(&silent)"),), DEVICE, (DEVICE, SYNCING)),
    Mistake("what says nothing stays noted", ((D + "acts/clear_landing.rs", "note.clone().without(&silent).without(&self.told)", "note.clone().without(&self.told)"),), DEVICE, (DEVICE, SYNCING)),
    Mistake("a name outlives the last link from its step", ((D + "landing.rs", "        self.names.retain(|(step, _)| linked_from.contains(step));\n", ""),), DEVICE, (DEVICE, SYNCING)),
    Mistake("the note of a roadmap that is gone stays", ((D + "roadmaps.rs", "        for &gone in held.shown().gone() {", "        for &gone in held.shown().gone().iter().take(0) {"),), SYNCING, (DEVICE, SYNCING)),
    Mistake("a roadmap counts as gone before the whole list has come", ((D + "reading.rs", "if noted.is_empty() || !self.is_whole(RoadmapScope::Account)? {", "if noted.is_empty() {"),), DEVICE, (DEVICE, SYNCING)),
    Mistake("a link from a step that stands bridges too", (("packages/products/crates/roadmap/src/reads/graph.rs", "let mut absent = parents.filter(|&&parent| self.links.is_absent(parent));", "let mut absent = parents;"),), GRAPHS, (GRAPHS, DEVICE)),
    Mistake("the foot tells while something lies over the page", ((R + "landed/LandedFoot.kt", "next(roadmap.landed, selected).takeIf { isUncovered }", "next(roadmap.landed, selected)"),), FOOT, (ROADMAP,)),
    Mistake("the foot stops telling once something lies over the page", ((R + "landed/LandedFoot.kt", "val landed = inFoot ?: next(roadmap.landed, selected).takeIf { isUncovered } ?: return null", "val landed = (inFoot ?: next(roadmap.landed, selected))?.takeIf { isUncovered } ?: return null"),), FOOT, (ROADMAP,)),
    Mistake("the foot never rests", ((R + "landed/LandedFoot.kt", "        telling.onPassed()\n", ""),), FOOT, (ROADMAP,)),
    Mistake("the page of a step leaves the foot telling of it", ((R + "landed/Landings.kt", "        if (inFoot == landed) leaveFoot()\n", ""),), FOOT, (ROADMAP,)),
    Mistake("a step that is selected stays under what the foot tells", ((R + "landed/Landings.kt", "(hasMadeWay || inFoot != null)", "hasMadeWay"),), FOOT, (ROADMAP,)),
    Mistake("what waits is told over a step that has just been selected", ((R + "landed/Landings.kt", "        if (hasMadeWay && selected != null) return null\n\n", ""),), FOOT, (ROADMAP,)),
    Mistake("what waits is not told on the Board while a step of the Graph is selected", ((R + "board/BoardPage.kt", "open.selected.takeIf { open.isGraph }", "open.selected"),), FOOT, (ROADMAP,)),
    Mistake("a step that was let go keeps what waits from being told", ((R + "landed/Landings.kt", "hasMadeWay = selected != null && (", "hasMadeWay = ("), (R + "landed/Landings.kt", "        if (hasMadeWay && selected != null) return null\n", "        if (hasMadeWay) return null\n")), FOOT, (ROADMAP,)),
    Mistake("what was told stays kept on the phone", ((R + "landed/Landings.kt", "        work.clearLanded(roadmap.id, landed)\n", ""),), FOOT, (ROADMAP,)),
    Mistake("a page forgets what the foot has told", ((R + "landed/Landings.kt", "(told + landed).distinct().filter", "landed.filter"),), FOOT, (ROADMAP,)),
    Mistake("one deleted step is told of as several", ((R + "landed/LandedWords.kt", "if (meeting.removed.size == 1)", "if (meeting.followed.size > 1)"),), FOOT, (ROADMAP,)),
    Mistake("a deleted roadmap stays among those left on their Graph", ((R + "RoadmapPages.kt", "views()?.leave(roadmap, isGraph = false)", "Unit"),), ROOM, (ROADMAP,)),
    Mistake("both kinds of meeting are cleared as one that came back", ((HERE + "app/src/main/kotlin/works/windmill/app/StoredRoadmap.kt", "is Meeting.Follows -> meeting.linkedFrom", "is Meeting.Follows -> emptyList()"),), KEEPER, (APP,)),
]
