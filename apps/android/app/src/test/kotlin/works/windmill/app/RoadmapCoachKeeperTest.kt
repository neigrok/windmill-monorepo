package works.windmill.app

import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.account.AccountDoors
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.ai.AiPasses
import works.windmill.app.ai.AllowanceReader
import works.windmill.app.ai.CoachTurns
import works.windmill.app.ai.PlayedAiService
import works.windmill.app.ai.ProductCoach
import works.windmill.app.ai.Said
import works.windmill.app.ai.Staying
import works.windmill.app.ai.ended
import works.windmill.app.ai.events
import works.windmill.app.ai.refusal
import works.windmill.app.ai.started
import works.windmill.app.ai.text
import works.windmill.app.ai.whole
import works.windmill.coach.AskedPicture
import works.windmill.coach.CoachRefusal
import works.windmill.coach.FieldKey
import works.windmill.coach.Message
import works.windmill.coach.Standing
import works.windmill.core.AiFeature
import works.windmill.core.LaneName
import works.windmill.roadmap.coach.ChatSubject
import works.windmill.roadmap.coach.EndedAnswer
import works.windmill.roadmap.coach.Receipt
import works.windmill.roadmap.coach.RoadmapPart
import works.windmill.roadmap.coach.proposal.FoundProposal
import works.windmill.roadmap.coach.proposal.Headline
import works.windmill.roadmap.coach.proposal.NamedStep
import works.windmill.roadmap.coach.proposal.OpenProposal
import works.windmill.roadmap.coach.proposal.Proposal
import works.windmill.roadmap.coach.proposal.ProposalEnd
import works.windmill.roadmap.coach.proposal.ProposalInShort
import works.windmill.roadmap.coach.proposal.ProposalRefusal
import works.windmill.roadmap.coach.proposal.ProposalStanding
import works.windmill.roadmap.coach.proposal.ProposedChange
import works.windmill.roadmap.coach.proposal.ProposedDetails
import works.windmill.roadmap.coach.proposal.WordsBefore
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.Mark
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.StepState
import works.windmill.system.Seal
import works.windmill.system.SessionVault

// Over the library and its own store, with the service played.
class RoadmapCoachKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    // What the app holds of Roadmap's Coach, put together as the app does it.
    private inner class Process(server: PlayedAiService, tests: CoroutineScope) : Staying {
        private val own = tests + Job(tests.coroutineContext.job)
        private val phone = phoneDevice(folder.root)
        private val phoneFile = phone.Lane()
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        private val answers = AiAnswersKeeper(phone, phoneFile, server, vault, { }, own)
        private val passes = AiPasses(phone, phoneFile, server, vault, { }, own)
        private val stored = StoredRoadmapCoach(phone)
        val store = Unsure(stored)
        val roadmap = RoadmapKeeper(StoredRoadmap(phone), NobodyShares, own)
        val turns = CoachTurns(
            phone,
            phoneFile,
            server,
            passes,
            ServiceCalls(server, { }),
            vault,
            { listOf(ProductCoach(stored::takeUp)) },
            this,
            { own.launch { readAgain() } },
            { _, turn, over -> coach.hearEnd(turn, over) },
            own,
        )
        private val asked = CoachCallsKeeper(LaneName.ROADMAP, store, turns, answers, AllowanceReader(server, passes) { }, AccountDoors(server) { }, vault, own)
        private val seat = CoachSeat(person = null, isChanging = false, isOffline = false, onSignIn = { }, onUpdate = { })
        val coach: RoadmapCoachKeeper =
            RoadmapCoachKeeper(store, { roadmap.roadmap?.roadmaps }, { asked.calls(seat) }, ::readAgain, phone::now, own)

        private suspend fun readAgain() {
            roadmap.readAgain()
            coach.readAgain()
        }

        override fun begin() = Unit

        override fun end() = Unit

        suspend fun opens(): String {
            answers.turn(AiFeature.COACH, isOn = true)
            turns.finish()
            roadmap.look()
            until { roadmap.roadmap != null }
            return roadmap.plant("Big roadmap", "")
        }

        suspend fun types(words: String, field: FieldKey) = assertTrue(checkNotNull(coach.question(field)).keep(words, picture = null))

        suspend fun asks(words: String, field: FieldKey, conversation: String? = null): String? {
            types(words, field)
            return checkNotNull(coach.calls.onSend)(field, conversation)
        }

        suspend fun dies() = own.coroutineContext.job.cancelAndJoin()
    }

    // What is asked may be done, or not, with nobody knowing which.
    private class Unsure(private val store: RoadmapCoachStore) : RoadmapCoachStore by store {
        var writes = true
        var isKnown = true

        override suspend fun apply(proposal: OpenProposal): ProposalEnd? {
            val end = if (writes) store.apply(proposal) else ProposalEnd.NotWritten
            return end.takeIf { isKnown }
        }

        override suspend fun conversations(current: String?, only: String?): RoadmapConversations? {
            val conversations = store.conversations(current, only) ?: return null

            return object : RoadmapConversations by conversations {
                override suspend fun delete(conversation: String): RoadmapEnd<Unit> {
                    val end = if (writes) conversations.delete(conversation) else RoadmapEnd.NotWritten
                    return if (isKnown) end else RoadmapEnd.NotKnown
                }
            }
        }
    }

    private fun inApp(server: PlayedAiService, steps: suspend Process.() -> Unit) = runBlocking {
        val app = Process(server, this)
        app.steps()
        app.dies()
    }

    private suspend fun until(isSo: () -> Boolean) = withTimeout(30_000) {
        while (!isSo()) delay(10)
    }

    private fun marks(roadmap: String, step: String) =
        calls("set_progress", """{"treeId":"$roadmap","nodeId":"$step","status":"complete"}""")

    // Another name for a step, and one more after it.
    private fun proposes(roadmap: String, step: String): Said {
        val renames = """{"op":"rename","nodeId":"$step","label":"Bigger roadmap"}"""
        val adds = """{"op":"add_step","ref":"new:small","label":"Small task","prerequisites":["$step"]}"""
        return proposes(roadmap, listOf(renames, adds))
    }

    private fun proposes(roadmap: String, changes: List<String>) =
        calls("propose_roadmap_change", """{"treeId":"$roadmap","changes":$changes}""")

    private fun calls(ability: String, input: String) = events { call ->
        val message = """{"role":"assistant","parts":[{"toolCall":{"id":"one","name":"$ability","input":$input}}],"carry":"wm-carry.v1.one"}"""
        val data = """{"stop":"tool_calls","message":$message,"charged":"0.01","allowance":null}"""
        started(call) + "id: 2\nevent: ended\ndata: $data\n\n"
    }

    @Test
    fun `what Coach does to a roadmap is seen there and in its answer, which waits until somebody has looked`() {
        val server = PlayedAiService()

        inApp(server) {
            val roadmap = opens()
            val step = this.roadmap.idOf(roadmap, "Big roadmap")
            val field = FieldKey(roadmap)
            server.says += marks(roadmap, step)
            server.says += whole()

            val conversation = checkNotNull(asks("Big question", field))
            turns.finish()
            withTimeout(30_000) { while (this@inApp.roadmap.board(roadmap).done.titles != listOf("Big roadmap")) delay(10) }

            val talks = coach.talks
            val talk = checkNotNull(talks.conversation(conversation))
            assertEquals(listOf("Big question", 2, true), listOf(talk.title, talk.count, talk.isWhole))
            val answer = talk.window(1, 1)?.single() as Message.Answer<RoadmapPart>
            assertEquals("Done" to Standing.Whole, answer.text to answer.standing)
            assertEquals(listOf(RoadmapPart.Wrote(0, Receipt(roadmap, step, "Big roadmap", Receipt.Change.Completed))), answer.parts)

            val subject = ChatSubject.OfRoadmap(roadmap, "Big roadmap")
            assertEquals(subject, talks.subject(conversation))
            val row = checkNotNull(talks.conversations(roadmap, only = null)?.window(0, 5)).single()
            assertEquals(listOf(conversation, "Big question", subject), listOf(row.id, row.title, row.about))

            assertEquals(EndedAnswer(field, conversation, hasAnswer = true), coach.unseen)
            coach.saw(field, "another-talk")
            assertEquals(EndedAnswer(field, conversation, hasAnswer = true), coach.unseen)
            coach.saw(field, conversation)
            assertNull(coach.unseen)
        }
    }

    private suspend fun Process.shown(conversation: String): ProposalInShort {
        val answer = coach.talks.conversation(conversation)?.window(1, 1)?.single() as Message.Answer<RoadmapPart>
        return (answer.parts.single() as RoadmapPart.Proposed).proposal
    }

    private suspend fun Process.read(conversation: String): OpenProposal {
        val found = coach.talks.proposal(conversation, shown(conversation).id)
        return (found as FoundProposal.Open).proposal
    }

    private suspend fun Process.told(): ProposalEnd {
        until { coach.proposals.outcome != null }
        return checkNotNull(coach.proposals.outcome).also(coach.proposals::take).end
    }

    @Test
    fun `what Coach proposes is read in words and on the map, and is made by the person's word alone`() {
        val server = PlayedAiService()

        inApp(server) {
            val roadmap = opens()
            val step = this.roadmap.idOf(roadmap, "Big roadmap")
            server.says += proposes(roadmap, step)
            server.says += whole()
            val conversation = checkNotNull(asks("Big question", FieldKey(roadmap)))
            turns.finish()

            val renames = ProposedChange("Bigger roadmap", Headline.Renames("Big roadmap"))
            val adds = ProposedChange("Small task", Headline.Adds)
            val card = shown(conversation)
            assertEquals(ProposalInShort(card.id, roadmap, ProposalStanding.Waiting, 2, listOf(renames, adds)), card)

            val open = read(conversation)
            val added = checkNotNull(open.read.added)
            val changes = listOf(
                ProposedDetails(renames, step, was = "Big roadmap", before = WordsBefore()),
                ProposedDetails(adds, added, requires = listOf(NamedStep("Bigger roadmap"))),
            )
            assertEquals(Proposal(roadmap, ProposalStanding.Waiting, changes, after = Counts(done = 0, total = 2)), open.read)
            assertEquals(listOf("Big roadmap"), this.roadmap.board(roadmap).upNext.titles)

            val graph = checkNotNull(open.graph())
            assertEquals(listOf(StepState.UpNext, StepState.Locked), List(graph.map.seats.count, graph.map::state))
            assertEquals(listOf(Mark.Changes, Mark.Comes) to listOf(Mark.Comes), graph.marks.steps to graph.marks.links)

            coach.proposals.apply(conversation, open)
            assertEquals(ProposalEnd.Stands(ProposalStanding.Applied), told())
            assertEquals(ProposalStanding.Applied, shown(conversation).standing)
            assertEquals(ProposalStanding.Applied, read(conversation).read.standing)
            assertEquals(listOf("Bigger roadmap"), this.roadmap.board(roadmap).upNext.titles)
            assertEquals(listOf("Small task"), this.roadmap.board(roadmap).locked.titles)

            coach.proposals.reject(conversation, card.id)
            assertEquals(ProposalEnd.Stands(ProposalStanding.Applied), told())
        }
    }

    @Test
    fun `the map of a proposal shows what stays, what changes and what goes`() {
        val server = PlayedAiService()

        inApp(server) {
            val roadmap = opens()
            val start = this.roadmap.idOf(roadmap, "Big roadmap")
            val (big, small) = listOf("Big task", "Small task").map { title ->
                val step = NewStep(checkNotNull(this.roadmap.newStepId(roadmap)), roadmap, title, requires = listOf(start))
                assertEquals(done, this.roadmap.create(step))
                step.id
            }

            val renames = """{"op":"rename","nodeId":"$big","label":"Bigger task"}"""
            val removes = """{"op":"remove_step","nodeId":"$small"}"""
            server.says += proposes(roadmap, listOf(renames, removes))
            server.says += whole()
            val conversation = checkNotNull(asks("Big question", FieldKey(roadmap)))
            turns.finish()

            val marks = checkNotNull(read(conversation).graph()).marks
            assertEquals(listOf(Mark.Stays, Mark.Changes, Mark.Goes) to listOf(Mark.Stays, Mark.Goes), marks.steps to marks.links)
        }
    }

    @Test
    fun `where nobody knows whether a proposal was applied, how it stands says so`() {
        val server = PlayedAiService()

        inApp(server) {
            val roadmap = opens()
            val step = this.roadmap.idOf(roadmap, "Big roadmap")
            server.says += proposes(roadmap, step)
            server.says += whole()
            val conversation = checkNotNull(asks("Big question", FieldKey(roadmap)))
            turns.finish()
            val open = read(conversation)

            store.isKnown = false
            store.writes = false
            coach.proposals.apply(conversation, open)
            assertEquals(ProposalEnd.NotWritten, told())

            store.writes = true
            coach.proposals.apply(conversation, open)
            assertEquals(ProposalEnd.Stands(ProposalStanding.Applied), told())

            store.isKnown = true
            assertEquals(true, coach.delete(conversation))
            assertEquals(FoundProposal.Gone, coach.talks.proposal(conversation, open.id))
            coach.proposals.reject(conversation, open.id)
            assertEquals(ProposalEnd.Refused(ProposalRefusal.Gone), told())
        }
    }

    @Test
    fun `a question that the service did not take is in its field again, and its person is told where`() {
        val server = PlayedAiService()
        server.says += refusal(429, "subject_exhausted")

        inApp(server) {
            val field = FieldKey(opens())
            asks("Big question", field)
            turns.finish()

            assertEquals("Big question", coach.question(field)?.text)
            assertEquals(CoachRefusal.Why.AllowanceLacksRoom, coach.calls.refusal?.why)
            assertEquals(EndedAnswer(field, conversation = null, hasAnswer = false), coach.unseen)
            coach.saw(FieldKey(), conversation = null)
            assertEquals(EndedAnswer(field, conversation = null, hasAnswer = false), coach.unseen)
            coach.saw(field, conversation = null)
            assertNull(coach.unseen)
        }
    }

    // As while the model prepares a change: it says nothing more for long, and the last words are what a person looks at.
    @Test
    fun `words that come right after others stand in the conversation though nothing follows them`() {
        val server = PlayedAiService()
        val rest = CompletableDeferred<String>()
        server.says += events(later = listOf(CompletableDeferred(text(3, "plan")), rest)) { started(it) + text(2, "Big ") }

        inApp(server) {
            val conversation = checkNotNull(asks("Big question", FieldKey(opens())))
            withTimeout(30_000) { while (answer(conversation) != "Big plan" to Standing.Working(latest = null)) delay(10) }

            rest.complete(ended(4))
            turns.finish()
            assertEquals("Big plan" to Standing.Whole, answer(conversation))
        }
    }

    private suspend fun Process.answer(conversation: String): Pair<String, Standing> {
        val answer = coach.talks.conversation(conversation)?.window(1, 1)?.single() as Message.Answer

        return answer.text to answer.standing
    }

    @Test
    fun `an answer that its person stopped waits for nobody`() {
        val server = PlayedAiService()
        val rest = CompletableDeferred<String>()
        server.says += events(later = listOf(rest)) { started(it) + text(2, "Big ") }

        inApp(server) {
            val conversation = checkNotNull(asks("Big question", FieldKey(opens())))
            until { turns.running?.textWrites != 0 }
            assertEquals(conversation, coach.calls.awaited?.conversation)
            checkNotNull(coach.calls.onStop)()
            rest.complete(ended(3))
            turns.finish()

            val answer = coach.talks.conversation(conversation)?.window(1, 1)?.single() as Message.Answer
            assertEquals(Standing.Stopped, answer.standing)
            assertNull(coach.unseen)
        }
    }

    @Test
    fun `a conversation is gone once it is deleted, and one of which nobody knows is looked for`() {
        val server = PlayedAiService()
        server.says += List(3) { whole() }

        inApp(server) {
            val field = FieldKey(opens())
            suspend fun talk() = checkNotNull(asks("Big question", field)).also { turns.finish() }
            suspend fun titles() = coach.talks.conversations("another-roadmap", only = null)?.window(0, 5)?.map { it.id }

            val first = talk()
            val second = talk()
            val third = talk()
            val before = coach.talks

            store.writes = false
            assertEquals(false, coach.delete(first))
            store.isKnown = false
            assertEquals(false, coach.delete(first))
            assertEquals(listOf(third, second, first), titles())

            store.writes = true
            assertEquals(true, coach.delete(first))
            store.isKnown = true
            assertEquals(true, coach.delete(third))
            assertEquals(true, coach.delete(third))
            assertEquals(listOf(second), titles())
            assertEquals(false, before === coach.talks)
            assertEquals(second, coach.unseen?.conversation)

            assertNull(coach.talks.conversation(first)?.title)
            assertNull(coach.talks.subject(first))
        }
    }

    @Test
    fun `each field keeps its own words and photo until they are asked, and another account begins with none waiting`() {
        val server = PlayedAiService()
        server.says += whole()

        inApp(server) {
            val roadmap = opens()
            val step = this.roadmap.idOf(roadmap, "Big roadmap")
            val fields = listOf(FieldKey(), FieldKey(roadmap), FieldKey(roadmap, step))
            for ((at, field) in fields.withIndex()) types("Question $at\uD83D", field)
            val photo = AskedPicture.Chosen("picture-of-the-big-task", "image/png", byteArrayOf(1, 2), byteArrayOf(3))
            assertEquals(true, checkNotNull(coach.question(FieldKey())).keep("All of it", photo))
            assertEquals(true, coach.questionBytes > 1_000)

            val kept = fields.map { coach.question(it)?.text }
            assertEquals(listOf("All of it", "Question 1\uFFFD", "Question 2\uFFFD"), kept)
            assertEquals(listOf<Byte>(1, 2), coach.question(FieldKey())?.picture?.bytes?.toList())

            val conversation = checkNotNull(checkNotNull(coach.calls.onSend)(fields.last(), null))
            turns.finish()
            assertEquals("", coach.question(fields.last())?.text)
            assertEquals(ChatSubject.OfStep(step, "Big roadmap", roadmap, "Big roadmap"), coach.talks.subject(conversation))

            coach.forgetEnded()
            assertNull(coach.unseen)
        }
    }
}
