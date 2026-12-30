package works.windmill.roadmap.coach

import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.semantics.AccessibilityAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.performSemanticsAction
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset
import kotlinx.coroutines.runBlocking
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.coach.AwaitedAnswer
import works.windmill.coach.CoachCalls
import works.windmill.coach.ComesTo
import works.windmill.coach.FieldKey
import works.windmill.coach.Standing
import works.windmill.coach.answered
import works.windmill.coach.question
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.coach.proposal.Follower
import works.windmill.roadmap.coach.proposal.Headline
import works.windmill.roadmap.coach.proposal.NamedStep
import works.windmill.roadmap.coach.proposal.Proposal
import works.windmill.roadmap.coach.proposal.ProposalRefusal
import works.windmill.roadmap.coach.proposal.ProposalStanding
import works.windmill.roadmap.coach.proposal.ProposedChange
import works.windmill.roadmap.coach.proposal.ProposedDetails
import works.windmill.roadmap.coach.proposal.RemovalCost
import works.windmill.roadmap.coach.proposal.Rewritten
import works.windmill.roadmap.coach.proposal.WordsBefore
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Mark
import works.windmill.roadmap.kept.NameSide
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.proposedGraph

// What Roadmap says with Coach of its own. The rest of a conversation is drawn in the gym's pictures.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class CoachPicturesTest {
    private val night = Phone(412, 839, night = true)
    private val day = Phone(412, 839)
    private val germanLargeText = Phone(360, 724, language = "de", textScale = 2f)

    private val sail = FakeRoadmap(
        "sail",
        "Learn to sail",
        listOf(
            FakeStep("rig", "Rig the boat", hue = Hue.Terracotta, doneAt = Instant.EPOCH),
            FakeStep("read", "Read the wind", "Learn to spot shifts in wind direction from the water.", hue = Hue.Sky),
            FakeStep("tie", "Tie a bowline", hue = Hue.Olive),
            FakeStep("solo", "Sail solo", hue = Hue.Gold, after = setOf("read", "tie")),
        ),
    )
    private val bread = FakeRoadmap("bread", "Bake bread", listOf(FakeStep("flour", "Buy flour")))
    private val ofSail = ChatSubject.OfRoadmap("sail", "Learn to sail")
    private val ofWind = ChatSubject.OfStep("read", "Read the wind", "sail", "Learn to sail")

    private val asked = question("q1", "Is this realistic?", "2030-01-31T10:00:00")
    private val realistic = answered<RoadmapPart>(
        "a1",
        "Mostly. The jump is Sail solo: it follows two steps, with no one aboard to catch a mistake.\n\nI marked what you told me, and Tie a bowline has two subtasks now.",
        "2030-01-31T10:00:10",
        read = ReadLine.OfRoadmap(steps = 4, hasPhoto = false),
        parts = listOf(
            RoadmapPart.Wrote(0, Receipt("sail", "rig", "Rig the boat", Receipt.Change.Completed)),
            RoadmapPart.Wrote(1, Receipt("sail", "tie", "Tie a bowline", Receipt.Change.AddedSubtasks(listOf("Buy a rope", "Tie it blind")))),
        ),
    )
    private val chat = FakeChat(
        "sail-talk",
        ofSail,
        listOf(asked, realistic),
        "Is this realistic?",
        steps = mapOf(
            "a1" to listOf(
                RoadmapReadStep.OfRoadmap("Learn to sail", steps = 4, done = 1),
                RoadmapReadStep.Progress(done = 1),
                RoadmapReadStep.OfStep("Tie a bowline", listOf(ReadField.Description, ReadField.Subtasks)),
                RoadmapReadStep.OfStep("Sail solo", emptyList()),
            ),
        ),
    )

    private val receipts = listOf(
        Receipt("sail", "read", "Read the wind", Receipt.Change.AddedSubtasks(listOf("Note the wind direction"))),
        Receipt("sail", "learn", "Learn to swim", Receipt.Change.Created(listOf("Read the wind", "Tie a bowline"))),
        Receipt("sail", "gone", "Buy a flag", Receipt.Change.Renamed, isThere = false),
        Receipt("sail", "read", "Read the wind", Receipt.Change.Described, isUndone = true),
    )
    private val wrote = answered("a1", "", "2030-01-31T10:00:10", parts = receipts.mapIndexed(RoadmapPart::Wrote))

    private val waiting = Proposed(2, ProposalStanding.Waiting)
    private val chats = listOf(
        chat.copy(comesTo = ComesTo.Made(waiting), goesWithIt = waiting.goes),
        FakeChat("wind-talk", ofWind, chat.messages, "How do I start?", comesTo = ComesTo.Made(Proposed(1, ProposalStanding.Applied))),
        FakeChat("bread-talk", ChatSubject.OfRoadmap("bread", "Bake bread"), chat.messages, "What’s next?"),
        FakeChat("all-talk", ChatSubject.EveryRoadmap, chat.messages, "Where did I stop?", comesTo = ComesTo.Made(Proposed(3, ProposalStanding.Outdated))),
    )

    // Two steps go, one comes in their place, and the last follows that.
    private val changes = listOf(
        ProposedDetails(
            ProposedChange("Sail with a coach", Headline.Adds),
            "coach",
            kind = "Practice",
            requires = listOf(NamedStep("Read the wind")),
        ),
        ProposedDetails(
            ProposedChange("Sail solo", Headline.Follows(NamedStep("Sail with a coach", isNew = true))),
            "solo",
            requires = listOf(NamedStep("Sail with a coach", isNew = true)),
            drops = listOf(NamedStep("Read the wind")),
            unlocks = 0,
        ),
        ProposedDetails(
            ProposedChange("Read the wind", Headline.Describes),
            "read",
            described = Rewritten("Learn to spot shifts in wind direction from the water.", "Name the wind before every start."),
        ),
        ProposedDetails(
            ProposedChange("Tie a bowline", Headline.Removes),
            "tie",
            isRemoved = true,
            cost = RemovalCost(isDone = false, listOf(Follower("Sail solo", listOf("Sail with a coach")))),
            before = WordsBefore(note = "Ask Jane Roe for a rope", subtasks = listOf("Buy a rope", "Tie it blind")),
        ),
    )
    private val drawn = runBlocking {
        val steps = listOf(
            sail.steps[0].copy(seat = -90f to -160f, nameAt = NameSide.Above),
            sail.steps[1].copy(seat = 90f to -60f, nameAt = NameSide.Above),
            sail.steps[2].copy(seat = -110f to 40f),
            sail.steps[3].copy(seat = -20f to 200f, after = setOf("read", "tie", "coach")),
            FakeStep("coach", "Sail with a coach", hue = Hue.Gold, after = setOf("read"), seat = 110f to 60f),
        )
        val marks = mapOf("coach" to Mark.Comes, "solo" to Mark.Changes, "read" to Mark.Changes, "tie" to Mark.Goes)
        val links = mapOf(
            ("read" to "coach") to Mark.Comes,
            ("coach" to "solo") to Mark.Comes,
            ("read" to "solo") to Mark.Goes,
            ("tie" to "solo") to Mark.Goes,
        )
        proposedGraph(sail.copy(steps = steps), marks, links)
    }
    private val read = Proposal("sail", ProposalStanding.Waiting, changes, after = Counts(done = 1, total = 4))
    private val proposal = FakeProposal("p1", read, drawn)
    private val refused = proposal.copy(read = read.copy(refusal = ProposalRefusal.RoadmapArriving))
    private val applied = proposal.standing(ProposalStanding.Applied)

    internal val all = listOf(
        talk("day", day),
        talk("night", night),
        talk("german-text-200", germanLargeText),
        talk("receipts", night, chat.copy(subject = ofWind, messages = listOf(question("q1", "Tidy this step up", "2030-01-31T10:00:00"), wrote))),
        talk("read", day) { act(hasText("Read your roadmap · 4 steps")) },
        room("new-chat", day) { act(hasText("Ask Coach")) },
        room("history", day) { openHistory() },
        room("delete", night) {
            openHistory()
            act(hasText("Is this realistic?"), SemanticsActions.OnLongClick)
            act(hasText("Delete conversation"))
        },

        room("foot-working", day, folder = "coach-door") { works() },
        room("foot-ready-german-text-200", germanLargeText, folder = "coach-door") { ends(hasAnswer = true) },
        room("foot-not-finished", night, folder = "coach-door") { ends(hasAnswer = false) },
        room("step", day, folder = "coach-door") { act(hasText("Read the wind")) },
        room("step-working", night, folder = "coach-door") {
            works()
            act(hasText("Read the wind"))
        },

        proposed("card", day, proposal),
        proposed("card-decided", night, applied, proposal.copy(id = "p2").standing(ProposalStanding.Outdated)),
        proposed("graph", day, proposal) { act(hasText("Review")) },
        proposed("graph-night", night, proposal) { act(hasText("Review")) },
        proposed("graph-german-text-200", germanLargeText, proposal) { act(hasText("Prüfen")) },
        proposed("changes", day, proposal) {
            act(hasText("Review"))
            act(hasText("Changes"))
        },
        proposed("changes-german-text-200", Phone(320, 640, language = "de", textScale = 2f), proposal) {
            act(hasText("Prüfen"))
            act(hasText("Änderungen"))
        },
        proposed("refused-german-text-200", germanLargeText, refused) {
            act(hasText("Prüfen"))
            act(hasText("Änderungen"))
        },
        proposed("record", night, applied) { act(hasText("Applied")) },
    )
    private val pictures = Pictures(all)

    // What the picture that is being taken shows.
    private lateinit var coach: CoachFake

    private fun ComposeUiTest.works() {
        val working = answered<RoadmapPart>("a1", "", "2030-01-31T10:00:10", Standing.Working(Ability.ReadRoadmap))
        coach.tell(chat.copy(messages = listOf(asked, working)))
        coach.calls = CoachCalls(awaited = AwaitedAnswer(chat.id, isStopping = false))
        waitForIdle()
    }

    private fun ComposeUiTest.ends(hasAnswer: Boolean) {
        coach.unseen = EndedAnswer(FieldKey("sail"), chat.id, hasAnswer)
        waitForIdle()
    }

    private fun ComposeUiTest.openHistory() {
        act(hasText("Ask Coach") or hasText("Coach fragen"))
        act(hasContentDescription("History") or hasContentDescription("Verlauf"))
    }

    private fun talk(name: String, phone: Phone, shown: FakeChat = chat, lead: ComposeUiTest.() -> Unit = {}) =
        room(name, phone, shown = listOf(shown)) {
            openHistory()
            act(hasText(shown.title))
            lead()
        }

    private fun proposed(name: String, phone: Phone, vararg proposals: FakeProposal, lead: ComposeUiTest.() -> Unit = {}): Picture {
        val parts = proposals.map { RoadmapPart.Proposed(it.inShort) }
        val answer = answered("a1", "Here is a gentler way to sail solo.", "2030-01-31T10:00:10", parts = parts)
        val shown = chat.copy(messages = listOf(asked, answer))

        return room(name, phone, folder = "coach-review", listOf(shown), proposals.toList()) {
            openHistory()
            act(hasText(shown.title))
            lead()
        }
    }

    private fun room(
        name: String,
        phone: Phone,
        folder: String = "coach",
        shown: List<FakeChat> = chats,
        proposals: List<FakeProposal> = emptyList(),
        lead: ComposeUiTest.() -> Unit,
    ) = Picture(folder, name, phone, sameEverywhere = false, lead = lead) {
        val scope = rememberCoroutineScope()
        val store = remember { RoadmapFake(listOf(sail, bread)) }
        val work = remember { RoadmapWork(store, scope) }
        remember { CoachFake(scope, shown, proposals).also { coach = it } }

        WindmillTheme(Palette.Roadmap) {
            RoadmapRoom(
                menu = { IconButton(Design.drawable.map, "Roadmap", {}) },
                Roadmap(store.moment, work, coach, Clock.fixed(Instant.parse("2030-01-31T12:00:00Z"), ZoneOffset.UTC)),
            )
        }
    }

    private fun ComposeUiTest.act(
        on: SemanticsMatcher,
        what: SemanticsPropertyKey<AccessibilityAction<() -> Boolean>> = SemanticsActions.OnClick,
    ) {
        onAllNodes(on and SemanticsMatcher.keyIsDefined(what)).onLast().performSemanticsAction(what)
        waitForIdle()
    }

    @Test
    fun `a conversation about a roadmap`() = pictures.assertUnchanged("coach")

    @Test
    fun `the way to Coach, and what goes on behind it`() = pictures.assertUnchanged("coach-door")

    @Test
    fun `what Coach proposes, on its card and in its review`() = pictures.assertUnchanged("coach-review")
}
