package works.windmill.roadmap

import android.os.Build
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.AccessibilityAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pinch
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.unit.dp
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin
import kotlin.math.sqrt
import kotlinx.coroutines.CompletableDeferred
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures
import works.windmill.pictures.onAndroid
import works.windmill.pictures.waitFor
import works.windmill.pictures.waitUntilSo
import works.windmill.roadmap.coach.CoachFake
import works.windmill.roadmap.coach.CoachPicturesTest
import works.windmill.roadmap.cover.LinkedRoadmap
import works.windmill.roadmap.kept.AsideChange
import works.windmill.roadmap.kept.AsideDeed
import works.windmill.roadmap.kept.AsideGroup
import works.windmill.roadmap.kept.AsideReason
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.BlockEnd
import works.windmill.roadmap.kept.Belongings
import works.windmill.roadmap.kept.Beside
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.Deletion
import works.windmill.roadmap.kept.Emphasis
import works.windmill.roadmap.kept.FakeFolder
import works.windmill.roadmap.kept.FakePlan
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.ForkEnd
import works.windmill.roadmap.kept.GuideAbove
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kept.LandedStep
import works.windmill.roadmap.kept.LegendKind
import works.windmill.roadmap.kept.Meeting
import works.windmill.roadmap.kept.NameSide
import works.windmill.roadmap.kept.NoteBlock
import works.windmill.roadmap.kept.NoteRun
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.Openers
import works.windmill.roadmap.kept.OwnLink
import works.windmill.roadmap.kept.PlannedStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Sharing
import works.windmill.roadmap.kept.StepLink
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kept.Subtask
import works.windmill.roadmap.kept.Subtree

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class PicturesTest {
    private val house = FakeRoadmap(
        "house",
        "Build a small house",
        listOf(
            FakeStep("plot", "Find a plot", hue = Hue.Olive, doneAt = Instant.parse("2030-01-31T08:00:00Z")),
            FakeStep("budget", "Agree on a budget", doneAt = Instant.parse("2030-01-30T08:00:00Z")),
            FakeStep("sketch", "Sketch the rooms", hue = Hue.Sky, doneAt = Instant.parse("2030-01-03T08:00:00Z")),
            FakeStep("visit", "Visit three houses", hue = Hue.Plum, doneAt = Instant.parse("2029-11-03T08:00:00Z")),
            FakeStep("permit", "Ask for the permit", "The town wants two copies of the drawings.", hue = Hue.Gold),
            FakeStep("course", "Take a carpentry course", hue = Hue.Olive),
            FakeStep("garden", "Plan the garden", hue = Hue.Terracotta, opens = OpenedRoadmap("garden", counts = Counts(2, 12))),
            FakeStep("lost", "Compare the heating", hue = Hue.Brick, opens = OpenedRoadmap("gone", state = OpenedState.Missing)),
            FakeStep("ground", "Pour the foundation", hue = Hue.Terracotta, after = setOf("permit")),
            FakeStep("frame", "Raise the frame", "Two copies of the plan stay on the site.", after = setOf("ground")),
            FakeStep("tools", "Buy the tools", hue = Hue.Brick, after = setOf("course", "permit")),
            FakeStep("roof", "Close the roof before the first snow falls in the valley", hue = Hue.Gold, after = setOf("frame")),
            FakeStep("wires", "Lay the wires", hue = Hue.Sky, after = setOf("roof")),
            FakeStep("floor", "Lay the floor", after = setOf("wires")),
            FakeStep("party", "Move in", hue = Hue.Plum, after = setOf("floor")),
        ),
    )
    // The same house, with all that a page can hold on the step that comes next.
    private val furnished = house.copy(
        steps = house.steps.map { step ->
            when (step.id) {
                "permit" -> step.copy(
                    description = "The town wants two copies of the drawings, one of them stamped by the architect.",
                    addedAt = Instant.parse("2030-01-20T17:00:00Z"),
                    links = listOf(link("https://example.com/permit", "How to ask for a permit")),
                    beside = Beside(
                        "Ask for Ms. Example.",
                        listOf(NoteBlock(isList = false, listOf(listOf(NoteRun("Ask for "), NoteRun("Ms. Example", Emphasis.Bold), NoteRun("."))))),
                        listOf(Subtask("stamp", "Get the stamp", isDone = true), Subtask("copies", "Print two copies", isDone = false)),
                        listOf(OwnLink("map", link("https://example.com/map", "The way to the town hall"))),
                    ),
                )
                "plot" -> step.copy(addedAt = Instant.parse("2030-01-20T17:00:00Z"))
                "frame" -> step.copy(after = setOf("ground", "tools", "budget"))
                else -> step
            }
        },
        about = RoadmapAbout(
            guide = "Move in before the winter.\n\nWe build with wood from nearby, and ask before we pay for help.",
            above = listOf(GuideAbove("Life in the country", "One big thing a year.")),
            kinds = listOf(
                LegendKind("learn", Kind(Hue.Olive, "Learn"), "Things you study", steps = 2),
                LegendKind("build", Kind(Hue.Terracotta, "Build"), "Things you make", steps = 6),
                LegendKind("milestone", Kind(Hue.Gold, "Milestone"), "Moments to celebrate", isRemovable = true),
                LegendKind(null, Kind(Hue.Sky, null), steps = 1),
            ),
            nextHue = Hue.Plum,
        ),
    )

    // The same house, with what happened in it since it was planned.
    private val lived = house.copy(
        steps = house.steps.mapIndexed { at, step ->
            step.copy(addedAt = Instant.parse(if (at < 6) "2030-01-31T07:40:00Z" else "2030-01-0${at / 4}T07:40:00Z"))
        },
    )

    private val shared = house.copy(sharing = Sharing("https://windmill.works/t/house", hasSubtrees = true))
    private val sharedFurnished = furnished.copy(sharing = shared.sharing)
    private val alone = house.copy(steps = house.steps.filter { it.id == "permit" })
    private val offline = SharingSeat(isSignedIn = true, isOffline = true)

    private fun link(address: String, title: String) = StepLink(address, title, "example.com", opens = address)

    private val garden = FakeRoadmap("garden", "Plan the garden", List(12) { FakeStep("bed $it", "Bed $it") })
    private val spanish = FakeRoadmap("spanish", "Speak Spanish with my neighbours in the summer", listOf(FakeStep("a"), FakeStep("b")))

    // The steps of the shared layout's `learn-to-sail.json` where that seats them, and one that opens a roadmap.
    private val sail = FakeRoadmap(
        "sail",
        "Learn to sail",
        listOf(
            FakeStep("choose", "Choose a sailing course", doneAt = Instant.EPOCH, seat = 0f to 0f, nameAt = NameSide.Below),
            step("parts", "Name the boat parts", Hue.Sky, 140.8f to 22.3f, NameSide.Above, "choose").copy(doneAt = Instant.EPOCH),
            step("rig", "Rig the boat", Hue.Terracotta, 189.3f to -57.3f, NameSide.Left, "parts").copy(doneAt = Instant.EPOCH),
            step("read", "Read the wind", Hue.Sky, 251.5f to 57.4f, NameSide.Below, "parts"),
            step("tie", "Tie a bowline", Hue.Olive, 147.7f to 104.3f, NameSide.Left, "parts"),
            step("leave", "Leave the dock", Hue.Terracotta, 237.8f to -136.9f, NameSide.Left, "rig", "read"),
            step("tri", "Sail a triangle", Hue.Olive, 286.4f to -216.5f, NameSide.Left, "leave"),
            step("solo", "Sail solo", Hue.Gold, 154.5f to 186.3f, NameSide.Right, "tri", "tie"),
            step("week", "Plan a week at sea", Hue.Plum, 60f to 230f, NameSide.Below, "tie")
                .copy(opens = OpenedRoadmap("week", counts = Counts(3, 8))),
        ),
    )

    // One of its steps opens a roadmap in which nothing stands yet.
    private val begun = sail.copy(
        steps = sail.steps.map { if (it.id == "week") it.copy(opens = OpenedRoadmap("week", counts = Counts(0, 0))) else it },
    )

    // Five thousand steps as a sunflower has its seeds.
    private val field = FakeRoadmap("field", "Five thousand steps", List(5_000) { at ->
        val turn = at * PI * (3 - sqrt(5.0))
        val far = 26 * sqrt(at.toDouble())
        FakeStep(
            "$at",
            "Step $at",
            hue = Hue.entries[at % 6],
            after = if (at == 0) emptySet() else setOf("${(at - 1) / 3}"),
            doneAt = Instant.EPOCH.takeIf { at < 1_500 },
            seat = (far * cos(turn)).toFloat() to (far * sin(turn)).toFloat(),
        )
    })

    // Somebody else's.
    private val voyage = FakeRoadmap("voyage", "Learn to sail around the world", listOf(FakeStep("knots", "Tie the first knots")))

    // The house with its garden, in which one step leads back to the house and another opens a roadmap that has no steps.
    private val nested = listOf(
        house.copy(
            steps = house.steps.sortedBy { it.id != "garden" }.map { step ->
                if (step.id != "garden") return@map step
                step.copy(setAside = 2, opens = OpenedRoadmap("garden", "Plan the garden", Counts(2, 5), home = "Life in the country", hasNamesake = true))
            },
        ),
        FakeRoadmap("life", "Life in the country", listOf(FakeStep("a"), FakeStep("b"))),
        FakeRoadmap(
            "garden",
            "Plan the garden",
            listOf(
                FakeStep("soil", "Turn the soil", hue = Hue.Olive, doneAt = Instant.parse("2030-01-30T08:00:00Z")),
                FakeStep("trees", "Plant two trees", hue = Hue.Olive, doneAt = Instant.parse("2030-01-30T08:00:00Z")),
                FakeStep("path", "Lay a path", hue = Hue.Sky),
                FakeStep("herbs", "Grow herbs", hue = Hue.Olive, opens = OpenedRoadmap("herbs", "Herbs", Counts(0, 0))),
                FakeStep("shed", "Build the shed", opens = OpenedRoadmap("house", "Build a small house", state = OpenedState.LoopsBack)),
            ),
            under = "life",
        ),
        FakeRoadmap("herbs", "Herbs", emptyList(), under = "garden"),
        spanish,
    )
    private val unnamed = FakeRoadmap("unnamed", null, emptyList())
    private val roadmaps = listOf(house, garden, spanish, unnamed)
    private val onSail = listOf(sail)

    private val allDone = house.copy(steps = house.steps.take(4))
    private val large = FakeRoadmap("large", "Five thousand steps", List(5_000) { at ->
        FakeStep("$at", "Step $at", after = if (at < 1_200) emptySet() else setOf("0"), doneAt = Instant.EPOCH.takeIf { at in 1..200 })
    })

    private val many = List(12) { at -> FakeRoadmap("$at", "Roadmap $at", List(at) { FakeStep("$at, $it") }) }

    private val folders = listOf(
        FakeFolder("empty", "Autumn", guide = "Only what can be done outside."),
        FakeFolder("home", "Home and garden"),
        FakeFolder("long", "Everything that I want to learn before the summer after next"),
        FakeFolder("work", "Work", guide = "Weekdays only, and never more than two of these at once.\n\nThe mornings are for the hard ones."),
    )

    // One folder is empty, one holds 200 roadmaps, and one has a long name.
    private val filed = listOf(house, garden.copy(folder = "long"), spanish, unnamed.copy(folder = "home")) +
        List(200) { at -> FakeRoadmap("$at", "Roadmap $at", listOf(FakeStep("$at")), folder = "work") }

    private val plan = FakePlan(
        "Learn to sail",
        List(9) { at ->
            PlannedStep("Lesson ${at + 1}", Hue.entries[at % 6], StepState.entries[if (at == 0) 2 else if (at < 4) 0 else 1])
        },
        branches = 2,
        done = 1,
        notes = 3,
    )

    private val setAside = listOf(
        AsideGroup(
            "Paint the boat",
            AsideReason.RoadmapDeleted,
            listOf(
                AsideChange("1", "Sand the hull", AsideDeed.NewStep, "Sand the hull"),
                AsideChange("2", "Choose a colour that will still look good after ten summers", AsideDeed.NoteEdited, "Not white."),
            ),
        ),
        AsideGroup("Build a small house", AsideReason.StepDeleted, listOf(AsideChange("3", "Ask the neighbours", AsideDeed.StepEdited, "On Sunday."))),
        AsideGroup(null, AsideReason.AccessEnded, listOf(AsideChange("4", "example.com", AsideDeed.LinkEdited, "example.com"))),
    )

    private val permit = "Ask for the permit"
    private val copied = "# Learn to sail"
    private val inGerman = mapOf(
        "Report roadmap" to "Roadmap melden",
        "Block this person" to "Diese Person blockieren",
        "Block" to "Blockieren",
        "Select" to "Auswählen",
        "Find a step" to "Schritt finden",
        "All roadmaps…" to "Alle Roadmaps…",
        "New folder" to "Neuer Ordner",
        "Move to folder" to "In Ordner verschieben",
        "Folder" to "Ordner",
        "Rename" to "Umbenennen",
        "Create" to "Erstellen",
        "New roadmap" to "Neue Roadmap",
        "A copied plan" to "Ein kopierter Plan",
        "A copied link" to "Ein kopierter Link",
        "Paste steps" to "Schritte einfügen",
        "Add next step" to "Nächsten Schritt hinzufügen",
        "Delete step" to "Schritt löschen",
        "Edit" to "Bearbeiten",
        "Roadmap details" to "Roadmap-Details",
        "Guide" to "Leitfaden",
        "Guides" to "Leitfäden",
        "Delete folder" to "Ordner löschen",
        "Kinds" to "Kategorien",
        "Activity" to "Aktivität",
        "Share" to "Teilen",
        "Discard all" to "Alle verwerfen",
        "Opens" to "Schaltet frei",
        "Only you" to "Nur du",
    )
    private val inBengali = mapOf(
        "Report roadmap" to "রোডম্যাপটা রিপোর্ট করুন",
        "Block this person" to "এই ব্যক্তিকে ব্লক করুন",
        "Block" to "ব্লক করুন",
        "Move to folder" to "ফোল্ডারে সরান",
        "Roadmap details" to "রোডম্যাপের বিবরণ",
        "All roadmaps…" to "সব রোডম্যাপ…",
        "Add next step" to "পরের ধাপ যোগ করুন",
        "Edit" to "এডিট করুন",
        "Kinds" to "ধরন",
        "Roadmap" to "রোডম্যাপ",
        "A copied link" to "কপি করা লিংক",
        "Opens" to "খোলে",
        "Activity" to "কার্যকলাপ",
        "Share" to "শেয়ার করুন",
        "Guide" to "গাইড",
        "Delete folder" to "ফোল্ডার মুছুন",
    )

    private val night = Phone(412, 839, night = true)
    private val day = Phone(412, 839)
    private val narrow = Phone(320, 640)
    private val german = Phone(360, 724, language = "de")
    private val bengali = Phone(360, 724, language = "bn", night = true)
    private val largeText = Phone(412, 839, textScale = 2f)
    private val germanAndLarge = Phone(360, 724, textScale = 2f, language = "de")
    private val onItsSide = Phone(839, 412)
    private val wide = Phone(840, 852)

    // Each page as the phones of different people show it.
    private val everyPhone = mapOf(
        "night" to night,
        "day" to day,
        "narrow" to narrow,
        "german" to german,
        "text-200" to largeText,
        "side" to onItsSide,
    )

    private val all =
        everywhere("board") { } +
            picture("board", "bengali", bengali) { } +
            picture("board", "wide", wide) { } +
            picture("board", "large", day, listOf(large)) { } +
            picture("board", "all-done", day, listOf(allDone)) { } +
            picture("board", "all-done-german", german, listOf(allDone)) { } +
            picture("board", "no-steps", night, listOf(house.copy(steps = emptyList()))) { } +
            picture("board", "unread", day, listOf(house.copy(isRead = false), garden)) { } +
            picture("board", "no-roadmap", day, emptyList()) { } +
            picture("board", "no-roadmap-night", night, emptyList()) { } +
            picture("board", "no-roadmap-text-200", largeText, emptyList()) { } +
            picture("board", "completed", day) { complete(permit) } +
            picture("board", "completed-night", night) { complete(permit) } +
            picture("board", "unlocked", day) { complete(permit); settle() } +
            picture("board", "refused", day) { refuseToDelete() } +
            overlaid("board", "swiped-right", day) { drag(permit, 130f) } +
            overlaid("board", "swiped-right-to-open", day) { drag("Plan the garden", 130f) } +
            overlaid("board", "swiped-left", night) { drag(permit, -130f) } +
            picture("board", "locked", day) { tap("Show all") } +
            picture("board", "done", day) { openDone() } +
            picture("board", "done-night", night) { openDone() } +
            picture("board", "done-text-200", largeText) { openDone() } +
            picture("board", "offline", day, seat = offline) { } +
            picture("board", "offline-bengali", bengali, seat = offline) { } +
            picture("board", "offline-german-text-200", germanAndLarge, seat = offline) { } +

            everywhere("graph", onSail) { openGraph() } +
            picture("graph", "bengali", bengali, onSail) { openGraph() } +
            picture("graph", "wide", wide, onSail) { openGraph() } +
            picture("graph", "five-thousand", day, listOf(field)) { openGraph() } +
            picture("graph", "selected", day, onSail) { openGraph(); select("Read the wind") } +
            picture("graph", "selected-night", night, onSail) { openGraph(); select("Sail solo") } +
            picture("graph", "selected-german", german, onSail) { openGraph(); select("Plan a week at sea") } +
            picture("graph", "selected-text-200", largeText, onSail) { openGraph(); select("Plan a week at sea") } +
            picture("graph", "selected-wide", wide, onSail) { openGraph(); select("Choose a sailing course") } +
            picture("graph", "opens-no-steps", day, listOf(begun)) { openGraph() } +
            picture("graph", "pinched-in", day, onSail) { openGraph(); pinchIn() } +
            picture("graph", "pinched-in-night", night, onSail) { openGraph(); pinchIn() } +
            picture("graph", "next-away", day, onSail) { openGraph(); goAway() } +
            overlaid("graph", "next-menu", day, onSail) { openGraph(); goAway(); act(hasContentDescription("Next"), SemanticsActions.OnLongClick) } +
            overlaid("graph", "step-menu", day, onSail) {
                openGraph()
                select("Read the wind")
                act(hasContentDescription("Read the wind, ", substring = true), SemanticsActions.OnLongClick)
            } +

            overlaid("menu", "step", day) { hold(permit) } +
            overlaid("menu", "step-night", night) { hold(permit) } +
            overlaid("menu", "step-german", german) { hold(permit) } +
            overlaid("menu", "step-text-200", largeText) { hold(permit) } +
            overlaid("menu", "opens-a-roadmap", day) { hold("Plan the garden") } +
            overlaid("menu", "done", day) { openDone(); hold("Find a plot") } +
            overlaid("menu", "foot", day) { holdPlus() } +
            overlaid("menu", "title", day) { tap(house.title) } +
            overlaid("menu", "title-night", night) { tap(house.title) } +
            overlaid("menu", "title-german", german) { tap(house.title) } +
            overlaid("menu", "title-text-200", largeText) { tap(house.title) } +
            overlaid("menu", "title-inside", day, nested) { goInside(); tap("Plan the garden") } +
            overlaid("menu", "title-inside-side", onItsSide, nested) { goInside(); tap("Plan the garden") } +
            overlaid("menu", "roadmap", day) { openList(); hold(garden.title) } +
            overlaid("menu", "recolor", day) { choose(); tap("Recolor") } +
            overlaid("menu", "recolor-night", night) { choose(); tap("Recolor") } +

            everywhere("choice") { choose() } +
            picture("choice", "none", day) { choose(); tap("Take a carpentry course"); tap(permit) } +

            everywhere("find") { find("copies") } +
            picture("find", "kinds", day) { find() } +
            picture("find", "kinds-night", night) { find() } +
            picture("find", "kind", day) { find(); tap("Learn") } +
            picture("find", "none", day) { find("bathroom") } +
            picture("find", "none-of-kind", day) {
                find()
                tap("Milestone")
                store.change("house") { steps -> steps.map { it.copy(hue = Hue.Sky) } }
                waitForIdle()
            } +
            picture("find", "none-german", german) { find("bathroom") } +

            picture("landed", "follows", day) { land(follows) } +
            picture("landed", "came-back", night) { land(cameBack) } +
            picture("landed", "follows-bengali", bengali) { land(follows) } +
            picture("landed", "came-back-german-text-200", germanAndLarge) { land(cameBack) } +
            picture("landed", "graph", day, onSail) { openGraph(); land(onMap) } +
            picture("landed", "step", day) { tap("Take a carpentry course"); land(follows) } +
            picture("landed", "step-german-text-200", germanAndLarge) { tap("Take a carpentry course"); land(follows) } +

            everywhere("list") { openList() } +
            picture("list", "many", day, many) { openList() } +
            picture("list", "none-found", day, many) { openList(); type("Sailing") } +

            everywhere("folders", filed) { openList() } +
            picture("folders", "bengali", bengali, filed) { openList() } +
            picture("folders", "found", day, filed) { openList(); type("roadmap 1") } +
            picture("folders", "found-german", german, filed) { openList(); type("garden") } +
            picture("folders", "found-text-200", largeText, filed) { openList(); type("garden") } +
            picture("folders", "german-text-200", germanAndLarge, filed) { openList() } +

            everywhere("folder", filed) { openFolder("Work") } +
            picture("folder", "bengali", bengali, filed) { openFolder("Work") } +
            picture("folder", "long-name", day, filed) { openFolder("Everything") } +
            picture("folder", "long-name-german-text-200", germanAndLarge, filed) { openFolder("Everything") } +
            picture("folder", "empty", day, filed) { openFolder("Autumn") } +
            picture("folder", "empty-night", night, filed) { openFolder("Autumn") } +
            picture("folder", "empty-german-text-200", germanAndLarge, filed) { openFolder("Autumn") } +
            overlaid("folder", "menu", day, filed) { openList(); holdFolder("Work") } +

            overlaid("folders", "row-menu", day, filed) { openList(); hold(house.title) } +
            overlaid("folders", "swiped-right", day, filed) { openList(); drag(spanish.title.orEmpty(), 130f) } +
            overlaid("folders", "swiped-right-night", night, filed) { openList(); drag(spanish.title.orEmpty(), 130f) } +

            overlaidEverywhere("move", filed) { openFolder("Everything"); askToMove(garden) } +
            overlaid("move", "bengali", bengali, filed) { openFolder("Everything"); askToMove(garden) } +
            overlaid("move", "german-text-200", germanAndLarge, filed) { openFolder("Everything"); askToMove(garden) } +
            overlaid("move", "in-no-folder", day, filed) { openList(); askToMove(spanish) } +
            overlaid("move", "first-folder", day) { openList(); askToMove(spanish) } +
            overlaid("move", "new-folder", day, filed, layers = 2) { openList(); askToMove(spanish); tap("New folder…") } +

            overlaidEverywhere("folder-name", filed) { nameFolder() } +
            overlaid("folder-name", "bengali", bengali, filed) { nameFolder() } +
            overlaid("folder-name", "taken", day, filed) { nameFolderAsAnother() } +
            overlaid("folder-name", "taken-night", night, filed) { nameFolderAsAnother() } +
            overlaid("folder-name", "taken-german-text-200", germanAndLarge, filed) { nameFolderAsAnother() } +
            overlaid("folder-name", "rename", day, filed) { openList(); holdFolder("Everything"); tap("Rename") } +

            everywhere("new-roadmap", emptyList()) { newRoadmap() } +
            picture("new-roadmap", "plan", day, emptyList()) { newRoadmap(); paste() } +
            picture("new-roadmap", "plan-night", night, emptyList()) { newRoadmap(); paste() } +
            picture("new-roadmap", "plan-german", german, emptyList()) { newRoadmap(); paste() } +
            picture("new-roadmap", "plan-text-200", largeText, emptyList()) { newRoadmap(); paste() } +
            picture("new-roadmap", "nothing-to-paste", day, emptyList()) { newRoadmap(); pasteNothing() } +
            overlaid("new-roadmap", "question", day, emptyList()) { leaveNewRoadmap() } +
            overlaid("new-roadmap", "question-night", night, emptyList()) { leaveNewRoadmap() } +
            overlaid("new-roadmap", "question-german", german, emptyList()) { leaveNewRoadmap() } +
            overlaid("new-roadmap", "question-text-200", largeText, emptyList()) { leaveNewRoadmap() } +

            overlaidEverywhere("new-step") { nameStep() } +
            overlaid("new-step", "places", day) { placeStep() } +
            overlaid("new-step", "places-night", night) { placeStep() } +
            overlaid("new-step", "places-german", german) { placeStep() } +
            overlaid("new-step", "places-bengali", bengali) { placeStep() } +
            overlaid("new-step", "places-text-200", largeText) { placeStep() } +
            overlaid("new-step", "empty", day) { tapSymbol("New step") } +
            overlaid("new-step", "refused", day) { nameStep(); refuse(Refusal.Full) { tap("Create") } } +

            overlaidEverywhere("paste-steps") { pasteSteps() } +
            overlaid("paste-steps", "refused", day) { pasteSteps(); refuse(Refusal.ChangedElsewhere) { tap("Add") } } +

            everywhere("step", listOf(furnished)) { tap(permit) } +
            picture("step", "bengali", bengali, listOf(furnished)) { tap(permit) } +
            picture("step", "wide", wide, listOf(furnished)) { tap(permit) } +
            picture("step", "bare", day) { tap("Take a carpentry course") } +
            picture("step", "locked", day, listOf(furnished)) { tap("Raise the frame") } +
            picture("step", "locked-night", night, listOf(furnished)) { tap("Raise the frame") } +
            picture("step", "unfolded", day, listOf(furnished)) { tap("Raise the frame"); unfold() } +
            picture("step", "done", day) { openDone(); tap("Agree on a budget") } +
            picture("step", "completed", day, listOf(furnished)) { tap(permit); tap("Complete") } +
            picture("step", "opens-a-roadmap", day) { tap("Plan the garden") } +
            picture("step", "new-subtask", day, listOf(furnished)) { tap(permit); type("Buy stamps", field = 1) } +
            picture("step", "new-subtask-night", night, listOf(furnished)) { tap(permit); type("Buy stamps", field = 1) } +
            picture("step", "not-saved", day, listOf(furnished)) { failToSave() } +
            picture("step", "not-saved-german", german, listOf(furnished)) { failToSave() } +
            picture("step", "changed-elsewhere", day, listOf(furnished)) { renameElsewhere() } +
            picture("step", "shared", day, listOf(sharedFurnished)) { tap(permit) } +
            picture("step", "shared-bengali", bengali, listOf(sharedFurnished)) { tap(permit) } +
            picture("step", "shared-german-text-200", germanAndLarge, listOf(sharedFurnished)) {
                tap(permit)
                onNode(hasScrollToNodeAction()).performScrollToNode(said("Only you"))
            } +
            overlaid("step", "menu", day, listOf(furnished)) { tap(permit); openStepMenu() } +
            overlaid("step", "menu-done", night, listOf(furnished)) { openDone(); tap("Agree on a budget"); openStepMenu() } +
            overlaid("step", "menu-german", german, listOf(furnished)) { tap(permit); openStepMenu() } +
            overlaid("step", "let-go", day, listOf(furnished)) { letGoOfDescription() } +
            picture("step", "history", day, listOf(furnished)) { openDone(); tap("Find a plot"); openStepMenu(); tap("History") } +

            everywhere("opens", nested) { tap("Plan the garden") } +
            picture("opens", "missing", day, nested) { tap("Compare the heating") } +
            picture("opens", "ring", day, nested) { goInside(); tap("Build the shed") } +
            picture("opens", "empty", night, nested) { goInside(); tap("Grow herbs") } +
            picture("opens", "board", day, nested) { goInside() } +
            everywhere("attach", nested) { attach("Plan the garden") } +
            picture("attach", "ordinary", day, nested) { attach(permit) } +
            picture("attach", "found", day, nested) { attach(permit); type("herbs") } +
            picture("attach", "none-other", day, listOf(house)) { attach(permit) } +
            picture("attach", "refused", day, nested) { attach(permit); refuse(Refusal.Other) { tap(spanish.title) } } +

            everywhere("pasted", nested) { pasteLink() } +
            picture("pasted", "bengali", bengali, nested) { pasteLink() } +
            picture("pasted", "german-text-200", germanAndLarge, nested) { pasteLink() } +
            picture("pasted", "signed-out", day, nested, seat = SharingSeat()) { pasteLink() } +
            picture("pasted", "forking", day, nested) { store.shared.held = CompletableDeferred(); pasteLink(); tap("Fork roadmap") } +
            picture("pasted", "not-forked", night, nested) { store.shared.end = ForkEnd.Unknown; pasteLink(); tap("Fork roadmap") } +
            picture("pasted", "on-its-way", day, nested) { pasteLink(voyage.copy(awaits = Awaits.Answers)) } +
            picture("pasted", "nowhere", day, nested) { pasteLink(null) } +
            picture("pasted", "nowhere-german-text-200", germanAndLarge, nested) { pasteLink(null) } +

            everyPhone.flatMap { (name, phone) -> linked(name, phone) } +
            linked("bengali", bengali) +
            linked("board", day) { showBoard() } +
            linked("board-night", night) { showBoard() } +
            linked("board-bengali", bengali) { showBoard() } +
            linked("board-german-text-200", germanAndLarge) { showBoard() } +
            linked("menu", day, shared) { tap(shared.title) } +
            linked("step", day, furnished, step = "permit") +
            linked("step-night", night, furnished, step = "frame") +
            linked("step-german-text-200", germanAndLarge, furnished, step = "permit") +
            linked("forking", day) { store.shared.held = CompletableDeferred(); tap("Fork roadmap") } +
            linked("not-forked", day) { store.shared.end = ForkEnd.Unknown; tap("Fork roadmap") } +
            linked("needs-a-connection", day, sail.copy(awaits = Awaits.Network)) +
            linked("closed", day, null) +
            linked("closed-signed-out", night, null, seat = SharingSeat()) +
            linked("closed-bengali", bengali, null, seat = SharingSeat()) +
            linked("closed-german-text-200", germanAndLarge, null, seat = SharingSeat()) +

            objected("report", day) { tap("Report roadmap") } +
            objected("report-bengali", bengali) { tap("Report roadmap") } +
            objected("report-german-text-200", germanAndLarge) { tap("Report roadmap"); type("Hier wird geschummelt.") } +
            objected("question", day) { tap("Block this person") } +
            objected("question-night", night) { tap("Block this person") } +
            objected("question-bengali", bengali) { tap("Block this person") } +
            objected("question-german-text-200", germanAndLarge) { tap("Block this person") } +
            objected("blocking", day) { store.shared.held = CompletableDeferred(); tap("Block this person"); tap("Block") } +
            objected("not-blocked", day, layers = 0) { store.shared.blockEnd = BlockEnd.NotDone; tap("Block this person"); tap("Block") } +
            objected("blocked", day, layers = 0) { tap("Block this person"); tap("Block") } +
            objected("blocked-night", night, layers = 0) { tap("Block this person"); tap("Block") } +
            objected("blocked-bengali", bengali, layers = 0) { tap("Block this person"); tap("Block") } +
            objected("blocked-german-text-200", germanAndLarge, layers = 0) { tap("Block this person"); tap("Block") } +

            overlaidEverywhere("step-details", listOf(furnished)) { openDetails() } +
            overlaid("step-details", "kind", onItsSide, listOf(furnished)) { openDetails(); tap("Kind") } +
            overlaid("step-details", "only-step", day, listOf(alone)) { openDetails() } +
            overlaid("step-details", "only-step-night", night, listOf(alone)) { openDetails() } +
            picture("step-details", "requires", day, listOf(furnished)) { openRequires() } +
            picture("step-details", "requires-night", night, listOf(furnished)) { openRequires() } +
            picture("step-details", "requires-text-200", largeText, listOf(furnished)) { openRequires() } +
            picture("step-details", "links", day, listOf(furnished)) { openDetails(); tap("Links") } +
            picture("step-details", "new-link", day, listOf(furnished)) { typeLink() } +
            picture("step-details", "new-link-text-200", largeText, listOf(furnished)) { typeLink() } +

            everywhere("details", listOf(furnished)) { openAbout() } +
            overlaid("details", "order", day, listOf(furnished)) { openAbout(); tap("Order") } +
            picture("details", "in-a-folder", day, filed) { openAboutGarden() } +
            picture("details", "in-a-folder-night", night, filed) { openAboutGarden() } +
            picture("details", "in-a-folder-bengali", bengali, filed) { openAboutGarden() } +
            picture("details", "in-a-folder-german-text-200", germanAndLarge, filed) { openAboutGarden() } +
            overlaid("details", "folder", day, filed) { openAboutGarden(); tap("Folder") } +
            overlaid("details", "folder-german-text-200", germanAndLarge, filed) { openAboutGarden(); tap("Folder") } +
            everywhere("activity", listOf(lived)) { openAbout(); tap("Activity") } +
            picture("activity", "unfolded", day, listOf(lived)) { openAbout(); tap("Activity"); tap("6 steps") } +
            picture("activity", "nothing-yet", day, listOf(house.copy(steps = listOf(FakeStep("plot", "Find a plot"))))) { openAbout(); tap("Activity") } +
            everywhere("kinds", listOf(furnished)) { openKinds() } +
            picture("kinds", "edited", day, listOf(furnished)) { openKinds(); tap("Edit") } +
            picture("kinds", "worn", day, listOf(furnished)) {
                openKinds()
                onNode(hasText("Build") and hasClickAction()).performTouchInput { swipeLeft() }
            } +
            everywhere("kind", listOf(furnished)) { openKinds(); tap("Build") } +
            picture("kind", "described", day, listOf(furnished)) { describeKind() } +
            picture("kind", "described-bengali", bengali, listOf(furnished)) { describeKind() } +
            picture("kind", "described-german-text-200", germanAndLarge, listOf(furnished)) { describeKind() } +
            everywhere("guide", listOf(furnished)) { openGuide() } +
            picture("guide", "none", day, listOf(house)) { openGuide() } +
            picture("guide", "written", day, listOf(furnished)) { writeGuide("Build it room by room.") } +
            picture("guide", "over", night, listOf(furnished)) { writeGuide("Build it room by room. ".repeat(44)) } +
            picture("guide", "gone", day, listOf(furnished)) { writeGuide("Build it room by room."); loseRoadmaps() } +
            picture("guide", "gone-night", night, listOf(furnished)) { writeGuide("Build it room by room."); loseRoadmaps() } +
            picture("guide", "gone-bengali", bengali, listOf(furnished)) { writeGuide("Build it room by room."); loseRoadmaps() } +
            picture("guide", "gone-german-text-200", germanAndLarge, listOf(furnished)) {
                writeGuide("Build it room by room.")
                loseRoadmaps()
            } +
            picture("guide", "gone-copied", night, listOf(furnished)) {
                writeGuide("Build it room by room.")
                loseRoadmaps()
                copyOnAndroid12()
            } +
            picture("guide", "gone-copied-german-text-200", germanAndLarge, listOf(furnished)) {
                writeGuide("Build it room by room.")
                loseRoadmaps()
                copyOnAndroid12()
            } +

            everywhere("set-aside") { openSetAside() } +
            picture("set-aside", "bengali", bengali) { openSetAside() } +
            picture("set-aside", "no-roadmap", day, emptyList(), setAside) { } +
            picture("set-aside", "no-roadmap-night", night, emptyList(), setAside) { } +
            picture("set-aside", "no-roadmap-german-text-200", Phone(360, 724, language = "de", textScale = 2f), emptyList(), setAside) { } +
            overlaid("set-aside", "menu", day) { openSetAside(); tapMore() } +
            overlaid("set-aside", "menu-night", night) { openSetAside(); tapMore() } +
            picture("set-aside", "copied", day) { openSetAside(); tapMore(); copyOnAndroid12() } +
            overlaid("set-aside", "discard", day) { openSetAside(); tapMore(); tap("Discard") } +
            overlaid("set-aside", "discard-all", night) { openSetAside(); tap("Discard all") } +
            overlaid("set-aside", "discard-all-german", german) { openSetAside(); tap("Discard all") } +
            overlaid("set-aside", "discard-all-text-200", largeText) {
                openSetAside()
                onNode(hasScrollToNodeAction()).performScrollToNode(hasText("Discard all"))
                tap("Discard all")
            } +

            overlaidEverywhere("share", listOf(shared)) { openShare() } +
            overlaid("share", "bengali", bengali, listOf(shared)) { openShare() } +
            overlaid("share", "german-text-200", germanAndLarge, listOf(shared)) { openShare() } +
            overlaid("share", "only-you", day) { openShare() } +
            overlaid("share", "soon", night, listOf(shared.copy(sharing = shared.sharing.copy(isHeard = false)))) { openShare() } +
            overlaid("share", "offline", day, listOf(shared), seat = SharingSeat(isSignedIn = true, isOffline = true)) { openShare() } +
            overlaid("share", "offline-night", night, listOf(shared), seat = SharingSeat(isSignedIn = true, isOffline = true)) { openShare() } +
            overlaid("share", "signed-out", day, seat = SharingSeat()) { openShare() } +
            overlaid("share", "signed-out-night", night, seat = SharingSeat()) { openShare() } +
            overlaid("share", "signed-out-german-text-200", germanAndLarge, seat = SharingSeat()) { openShare() } +

            overlaidEverywhere("deletion") { askToDeleteGarden() } +
            overlaid("deletion", "steps", day) { choose(); tap("Delete 2 steps") } +
            overlaid("deletion", "roadmap", night) { openList(); hold(garden.title); tap("Delete roadmap") } +
            overlaid("deletion", "folder", day, filed) { askToDeleteFolder("Work") } +
            overlaid("deletion", "folder-night", night, filed) { askToDeleteFolder("Work") } +
            overlaid("deletion", "folder-bengali", bengali, filed) { askToDeleteFolder("Work") } +
            overlaid("deletion", "folder-german-text-200", germanAndLarge, filed) { askToDeleteFolder("Everything") } +
            overlaid("deletion", "folder-with-a-guide-alone", day, filed) { askToDeleteFolder("Autumn") } +

            picture("folder-guide", "day", day, filed) { openGuideOfFolder() } +
            picture("folder-guide", "bengali", bengali, filed) { openGuideOfFolder() } +
            picture("folder-guide", "german-text-200", germanAndLarge, filed) { openGuideOfFolder() } +
            picture("folder-guide", "written", night, filed) { writeGuideOfFolder() } +
            picture("folder-guide", "gone", day, filed) { writeGuideOfFolder(); loseFolders() } +
            picture("folder-guide", "gone-night", night, filed) { writeGuideOfFolder(); loseFolders() } +
            picture("folder-guide", "gone-german-text-200", germanAndLarge, filed) { writeGuideOfFolder(); loseFolders() }
    private val pictures = Pictures(all)

    private fun ComposeUiTest.goInside() {
        tap("Plan the garden")
        tap("Open roadmap")
    }

    private fun ComposeUiTest.attach(step: String) {
        hold(step)
        tap("Edit")
        tap("Roadmap")
    }

    // The address of a roadmap that somebody else has, or had.
    private fun ComposeUiTest.pasteLink(found: FakeRoadmap? = voyage) {
        found?.let { store.shared.known[it.id] = it }
        attach(permit)
        copy("https://windmill.works/t/voyage")
        onNode(hasScrollToNodeAction()).performScrollToNode(said("A copied link"))
        tap("A copied link")
        waitUntilSo { store.shared.lookedAt.isNotEmpty() }
        waitForIdle()
    }

    private fun step(id: String, title: String, hue: Hue, seat: Pair<Float, Float>, nameAt: NameSide, vararg after: String) =
        FakeStep(id, title, hue = hue, after = after.toSet(), seat = seat, nameAt = nameAt)

    // A step that somebody made while another device deleted the one before it, one that they changed meanwhile, and one on a map.
    private val follows = landed("course", "Take a carpentry course", "Find a shop", "Find a plot")
    private val cameBack = LandedStep("garden", "Plan the garden", Meeting.CameBack)
    private val onMap = landed("read", "Read the wind", "Name the sails", "Name the boat parts")

    private fun landed(step: String, title: String, removed: String, followed: String) = LandedStep(
        step,
        title,
        Meeting.Follows(listOf("gone"), listOf(removed), listOf(followed), madeAt = Instant.parse("2030-01-30T12:00:00Z")),
    )

    private fun ComposeUiTest.land(landed: LandedStep) {
        store.land(store.moment.roadmaps.first().id, landed)
        waitForIdle()
    }

    // What the picture that is being taken shows.
    private lateinit var store: RoadmapFake

    private fun picture(
        folder: String,
        name: String,
        phone: Phone,
        shown: List<FakeRoadmap> = roadmaps,
        aside: List<AsideGroup> = if (shown.isEmpty()) emptyList() else setAside,
        seat: SharingSeat = SharingSeat(isSignedIn = true),
        lead: ComposeUiTest.() -> Unit,
    ) = listOf(Picture(folder, name, phone, lead = lead) { Room(shown, aside, seat) })

    // A window over the page is a layer, and one over that window the second.
    private fun overlaid(
        folder: String,
        name: String,
        phone: Phone,
        shown: List<FakeRoadmap> = roadmaps,
        layers: Int = 1,
        seat: SharingSeat = SharingSeat(isSignedIn = true),
        lead: ComposeUiTest.() -> Unit,
    ) = listOf(Picture(folder, name, phone, layers = layers, lead = lead) { Room(shown, seat = seat) })

    // What a link opens. None is somebody's roadmap that is private.
    private fun linked(
        name: String,
        phone: Phone,
        roadmap: FakeRoadmap? = sail,
        step: String? = null,
        seat: SharingSeat = SharingSeat(isSignedIn = true),
        lead: ComposeUiTest.() -> Unit = {},
    ) = listOf(Picture("cover", name, phone, layers = if (name == "menu") 1 else 0, lead = lead) { Linked(roadmap, step, seat) })

    // What a reader has against a roadmap, or against the person who made it.
    private fun objected(name: String, phone: Phone, layers: Int = 1, lead: ComposeUiTest.() -> Unit) = listOf(
        Picture(
            "objections",
            name,
            phone,
            layers = layers,
            lead = {
                tap(shared.title)
                lead()
            },
        ) { Linked(shared, step = null, SharingSeat(isSignedIn = true)) },
    )

    private fun everywhere(folder: String, shown: List<FakeRoadmap> = roadmaps, lead: ComposeUiTest.() -> Unit) =
        everyPhone.flatMap { (name, phone) -> picture(folder, name, phone, shown, lead = lead) }

    private fun overlaidEverywhere(folder: String, shown: List<FakeRoadmap> = roadmaps, lead: ComposeUiTest.() -> Unit) =
        everyPhone.flatMap { (name, phone) -> overlaid(folder, name, phone, shown, lead = lead) }

    // Acts as TalkBack does. A finger leaves a ripple, which fades by the clock on the wall.
    private fun ComposeUiTest.act(on: SemanticsMatcher, what: SemanticsPropertyKey<AccessibilityAction<() -> Boolean>>) {
        onAllNodes(on and SemanticsMatcher.keyIsDefined(what)).onFirst().performSemanticsAction(what)
        waitForIdle()
    }

    private fun said(english: String) = listOfNotNull(english, inGerman[english], inBengali[english]).map { hasText(it) }.reduce(SemanticsMatcher::or)

    private fun ComposeUiTest.tap(words: String?) = act(said(words.orEmpty()), SemanticsActions.OnClick)

    private fun ComposeUiTest.hold(words: String?) = act(said(words.orEmpty()), SemanticsActions.OnLongClick)

    private val plus = hasContentDescription("New step") or hasContentDescription("Neuer Schritt")

    private fun ComposeUiTest.tapSymbol(says: String) = act(hasContentDescription(says) or plus, SemanticsActions.OnClick)

    private fun ComposeUiTest.holdPlus() = act(plus, SemanticsActions.OnLongClick)

    private fun ComposeUiTest.type(words: String, field: Int = 0) {
        onAllNodes(hasSetTextAction())[field].performTextReplacement(words)
        waitForIdle()
    }

    // The finger is still down.
    private fun ComposeUiTest.drag(row: String, by: Float) {
        onNode(hasText(row) and hasClickAction()).performTouchInput {
            down(center)
            repeat(10) { moveBy(Offset(by / 10, 0f)) }
        }
        waitForIdle()
    }

    private fun ComposeUiTest.complete(step: String) {
        onNode(hasText(step) and hasClickAction()).performCustomAccessibilityActionWithLabel("Complete")
        waitForIdle()
    }

    // The tick has gone, and the light of what it unlocked is still on.
    private fun ComposeUiTest.settle() {
        mainClock.advanceTimeBy(2_100)
        waitForIdle()
    }

    private fun ComposeUiTest.refuse(why: Refusal, act: ComposeUiTest.() -> Unit) {
        store.refusal = why
        act()
    }

    private fun ComposeUiTest.refuseToDelete() = refuse(Refusal.KeepsOneStart) {
        hold(permit)
        tap("Delete step")
    }

    private fun ComposeUiTest.choose() {
        hold(permit)
        tap("Select")
        tap("Take a carpentry course")
    }

    private fun ComposeUiTest.find(words: String = "") {
        tap(house.title)
        tap("Find a step")
        if (words.isNotEmpty()) type(words)
    }

    // Its door stands at the end of the list.
    private fun ComposeUiTest.openDone() {
        onNode(hasScrollToNodeAction()).performScrollToNode(hasText("Done"))
        tap("Done")
    }

    private val map = hasContentDescription("Graph, ", substring = true)

    private fun ComposeUiTest.openGraph() =
        act(listOf("Show Graph", "Graph anzeigen", "গ্রাফ দেখান").map { hasContentDescription(it) }.reduce(SemanticsMatcher::or), SemanticsActions.OnClick)

    private fun ComposeUiTest.showBoard() =
        act(listOf("Show Board", "Board anzeigen", "বোর্ড দেখান").map { hasContentDescription(it) }.reduce(SemanticsMatcher::or), SemanticsActions.OnClick)

    // As TalkBack does, which finds every step in its place over the map.
    private fun ComposeUiTest.select(step: String) =
        act(hasContentDescription("$step, ", substring = true) and hasAnyAncestor(map), SemanticsActions.OnClick)

    private fun ComposeUiTest.deselect() {
        onNode(map).performTouchInput { click(Offset(24.dp.toPx(), centerY)) }
        waitForIdle()
    }

    private fun ComposeUiTest.pinchIn() {
        onNode(map).performTouchInput {
            pinch(center - Offset(40f, 0f), center - Offset(120f, 0f), center + Offset(40f, 0f), center + Offset(120f, 0f))
        }
        waitForIdle()
    }

    // As far in as the map goes, where a step that can be done is out of sight.
    private fun ComposeUiTest.goAway() {
        repeat(3) { pinchIn() }
        select("Sail a triangle")
        deselect()
    }

    private fun ComposeUiTest.openList() {
        act(hasText(house.title.orEmpty()) or hasText("Roadmap 0"), SemanticsActions.OnClick)
        tap("All roadmaps…")
    }

    // The words of a folder's row stand in what TalkBack says of it.
    private fun folder(name: String) = hasContentDescription(name, substring = true)

    private fun ComposeUiTest.openFolder(name: String) {
        openList()
        act(folder(name), SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.holdFolder(name: String) = act(folder(name), SemanticsActions.OnLongClick)

    private fun ComposeUiTest.askToMove(roadmap: FakeRoadmap) {
        hold(roadmap.title)
        tap("Move to folder")
    }

    private fun ComposeUiTest.nameFolder() {
        openList()
        val newFolder = hasContentDescription("New folder") or hasContentDescription("Neuer Ordner") or hasContentDescription("নতুন ফোল্ডার")
        act(newFolder, SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.nameFolderAsAnother() {
        nameFolder()
        // The search under it is a field too.
        type("home and garden", field = 1)
        tap("Create")
    }

    private fun ComposeUiTest.askToDeleteFolder(name: String) {
        store.openersElsewhere = 2
        openList()
        holdFolder(name)
        tap("Delete folder")
    }

    private fun ComposeUiTest.openGuideOfFolder() {
        openList()
        holdFolder("Work")
        tap("Guide")
    }

    private fun ComposeUiTest.writeGuideOfFolder() {
        openGuideOfFolder()
        act(hasContentDescription("Edit") or hasContentDescription("Bearbeiten"), SemanticsActions.OnClick)
        type("Weekdays only, and never more than three of these at once.")
    }

    private fun ComposeUiTest.loseFolders() {
        store.changeFolders { emptyList() }
        waitForIdle()
    }

    private fun ComposeUiTest.openSetAside() {
        tap(house.title)
        act(hasText("4", substring = true) and (hasText("set aside", substring = true) or hasText("zurückgestellt", substring = true) or hasText("সরিয়ে", substring = true)), SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.tapMore() = act(hasContentDescription("More"), SemanticsActions.OnClick)

    // From 13 on Android says by itself that something is copied.
    private fun ComposeUiTest.copyOnAndroid12() = onAndroid(Build.VERSION_CODES.S_V2) {
        act(hasText("Copy") or hasContentDescription("Copy") or hasContentDescription("Kopieren"), SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.newRoadmap() = tap("New roadmap")

    private fun ComposeUiTest.leaveNewRoadmap() {
        newRoadmap()
        type("Bake bread")
        act(hasContentDescription("Close") or hasContentDescription("Schließen"), SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.paste() {
        copy(copied)
        tap("A copied plan")
        waitFor(hasText("Lesson 1", substring = true))
    }

    private fun ComposeUiTest.pasteNothing() {
        copy("")
        tap("A copied plan")
        waitFor(hasText("No text to paste", substring = true))
    }

    private fun ComposeUiTest.pasteSteps() {
        copy(copied)
        holdPlus()
        tap("Paste steps")
        waitFor(hasText("Lesson 1", substring = true))
    }

    private fun ComposeUiTest.nameStep() {
        hold(permit)
        tap("Add next step")
        type("Hang the front door")
        type("Oak, and painted green on the outside.", field = 1)
    }

    // Between the permit and the garden.
    private fun ComposeUiTest.placeStep() {
        nameStep()
        act(hasClickAction(), SemanticsActions.Expand)
        tap("Opens")
        tap("Plan the garden")
        act(listOf("Back", "Zurück", "ফিরে যান").map { hasContentDescription(it) }.reduce(SemanticsMatcher::or), SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.askToDeleteGarden() {
        hold("Plan the garden")
        tap("Delete step")
    }

    private fun ComposeUiTest.unfold() = act(hasText("Needs 2 steps", substring = true), SemanticsActions.OnClick)

    private fun ComposeUiTest.failToSave() {
        tap(permit)
        type("Buy stamps", field = 1)
        store.writes = false
        act(hasContentDescription("Save") or hasContentDescription("Speichern"), SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.renameElsewhere() {
        tap(permit)
        type("Ask the town for the permit")
        store.change("house") { steps -> steps.map { if (it.id == "permit") it.copy(title = "Ask for both permits") else it } }
        waitForIdle()
    }

    private fun ComposeUiTest.openStepMenu() =
        act(hasContentDescription("Open the menu") or hasContentDescription("Menü öffnen"), SemanticsActions.OnClick)

    private fun ComposeUiTest.letGoOfDescription() {
        tap(permit)
        tap("The town wants two copies of the drawings, one of them stamped by the architect.")
        type("The town wants three copies.", field = 1)
        act(hasContentDescription("Discard changes"), SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.openDetails() {
        hold(permit)
        tap("Edit")
    }

    private fun ComposeUiTest.typeLink() {
        openDetails()
        tap("Links")
        tap("New link")
        type("https://example.com/permit")
    }

    private fun ComposeUiTest.openAbout() {
        act(hasText(house.title.orEmpty()), SemanticsActions.OnClick)
        tap("Roadmap details")
    }

    private fun ComposeUiTest.openShare() {
        act(hasText(house.title.orEmpty()), SemanticsActions.OnClick)
        tap("Share")
    }

    private fun ComposeUiTest.openAboutGarden() {
        openFolder("Everything")
        // Its row, and then the title of its Board.
        repeat(2) { tap(garden.title) }
        tap("Roadmap details")
    }

    private fun ComposeUiTest.openKinds() {
        openAbout()
        tap("Kinds")
    }

    private fun ComposeUiTest.describeKind() {
        openKinds()
        tap("Build")
        type("Things you make with your own hands, from the first sketch to the last coat", field = 1)
    }

    private fun ComposeUiTest.openGuide() {
        openAbout()
        act(said("Guide") or said("Guides"), SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.writeGuide(words: String) {
        openGuide()
        act(hasContentDescription("Edit") or hasContentDescription("Bearbeiten") or hasContentDescription("এডিট করুন"), SemanticsActions.OnClick)
        type(words)
    }

    private fun ComposeUiTest.loseRoadmaps() {
        store.change { emptyList() }
        waitForIdle()
    }

    private fun ComposeUiTest.openRequires() {
        openDetails()
        tap("Requires")
    }

    private val clock = Clock.fixed(Instant.parse("2030-01-31T12:00:00Z"), ZoneOffset.UTC)

    @Composable
    private fun Linked(roadmap: FakeRoadmap?, step: String?, seat: SharingSeat) {
        val scope = rememberCoroutineScope()
        val work = remember {
            store = RoadmapFake(listOf(garden))
            roadmap?.let { store.shared.known[it.id] = it }
            RoadmapWork(store, scope)
        }

        val address = "https://windmill.works/t/${roadmap?.id ?: "private"}" + step?.let { "#?step=$it" }.orEmpty()
        WindmillTheme(Palette.Roadmap) {
            LinkedRoadmap(address, Roadmap(store.moment, work, clock = clock, sharing = seat), onClose = {})
        }
    }

    @Composable
    private fun Room(shown: List<FakeRoadmap>, aside: List<AsideGroup> = setAside, seat: SharingSeat = SharingSeat(isSignedIn = true)) {
        val scope = rememberCoroutineScope()
        val roadmap = remember {
            store = RoadmapFake(shown, aside, folders = if (shown === filed) folders else emptyList())
            store.plans[copied] = plan
            store.deletions["garden"] = Deletion.OfStep(
                "house",
                "garden",
                "Plan the garden",
                Belongings(Subtree(12), hasNote = true, subtasks = 1, links = 2),
                Openers(steps = 3, roadmaps = 2, listOf("Speak Spanish", "Summer"), openSubtrees = false),
                losesWords = false,
            )
            RoadmapWork(store, scope)
        }

        val coach = remember { CoachFake(scope) }

        WindmillTheme(Palette.Roadmap) {
            RoadmapRoom(
                menu = { IconButton(Design.drawable.map, "Roadmap", {}) },
                Roadmap(store.moment, roadmap, coach, clock, sharing = seat),
            )
        }
    }

    @Test
    fun `the Board`() = pictures.assertUnchanged("board")

    @Test
    fun `the Graph`() = pictures.assertUnchanged("graph")

    @Test
    fun `the menus`() = pictures.assertUnchanged("menu")

    @Test
    fun `several steps chosen`() = pictures.assertUnchanged("choice")

    @Test
    fun `a search`() = pictures.assertUnchanged("find")

    @Test
    fun `a step that met what another device did`() = pictures.assertUnchanged("landed")

    @Test
    fun `all roadmaps`() = pictures.assertUnchanged("list")

    @Test
    fun `all roadmaps by folder`() = pictures.assertUnchanged("folders")

    @Test
    fun `a folder`() = pictures.assertUnchanged("folder")

    @Test
    fun `where a roadmap goes`() = pictures.assertUnchanged("move")

    @Test
    fun `the name of a folder`() = pictures.assertUnchanged("folder-name")

    @Test
    fun `the guide of a folder`() = pictures.assertUnchanged("folder-guide")

    @Test
    fun `a new roadmap`() = pictures.assertUnchanged("new-roadmap")

    @Test
    fun `a new step`() = pictures.assertUnchanged("new-step")

    @Test
    fun `a step`() = pictures.assertUnchanged("step")

    @Test
    fun `a step that opens a roadmap`() = pictures.assertUnchanged("opens")

    @Test
    fun `the roadmaps that a step may open`() = pictures.assertUnchanged("attach")

    @Test
    fun `somebody else's roadmap by its link`() = pictures.assertUnchanged("pasted")

    @Test
    fun `what a link opens`() = pictures.assertUnchanged("cover")

    @Test
    fun `a roadmap is reported, and the person who made it is blocked`() = pictures.assertUnchanged("objections")

    @Test
    fun `a step's details`() = pictures.assertUnchanged("step-details")

    @Test
    fun `a roadmap's details`() = pictures.assertUnchanged("details")

    @Test
    fun `the activity of a roadmap`() = pictures.assertUnchanged("activity")

    @Test
    fun `who can see a roadmap`() = pictures.assertUnchanged("share")

    @Test
    fun `the kinds of a roadmap`() = pictures.assertUnchanged("kinds")

    @Test
    fun `one kind`() = pictures.assertUnchanged("kind")

    @Test
    fun `a guide`() = pictures.assertUnchanged("guide")

    @Test
    fun `copied steps`() = pictures.assertUnchanged("paste-steps")

    @Test
    fun `what was set aside`() = pictures.assertUnchanged("set-aside")

    @Test
    fun `the questions before a deletion`() = pictures.assertUnchanged("deletion")

    @Test
    fun `every picture is taken and none is left over`() =
        Pictures(all + CoachPicturesTest().all).assertComplete(heaviest = 12_300_000)
}
