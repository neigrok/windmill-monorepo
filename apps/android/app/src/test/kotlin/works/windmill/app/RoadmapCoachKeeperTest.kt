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
import works.windmill.app.ai.CoachTurns
import works.windmill.app.ai.PlayedAiService
import works.windmill.app.ai.ProductCoach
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
        val roadmap = RoadmapKeeper(StoredRoadmap(phone), own)
        val turns = CoachTurns(
            phone,
            phoneFile,
            server,
            passes,
            { listOf(ProductCoach(stored::takeUp)) },
            this,
            { own.launch { readAgain() } },
            { _, turn, over -> coach.hearEnd(turn, over) },
            own,
        )
        private val asked = CoachCallsKeeper(LaneName.ROADMAP, store, turns, answers, AccountDoors(server) { }, vault, own)
        private val seat = CoachSeat(person = null, isChanging = false, onSignIn = { }, onUpdate = { })
        val coach: RoadmapCoachKeeper = RoadmapCoachKeeper(store, { roadmap.roadmap?.roadmaps }, { asked.calls(seat) }, phone::now, own)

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

    // A deletion may be done, or not, with nobody knowing which.
    private class Unsure(private val store: RoadmapCoachStore) : RoadmapCoachStore by store {
        var deletes = true
        var isKnown = true

        override suspend fun conversations(current: String?, only: String?): RoadmapConversations? {
            val conversations = store.conversations(current, only) ?: return null

            return object : RoadmapConversations by conversations {
                override suspend fun delete(conversation: String): RoadmapEnd<Unit> {
                    val end = if (deletes) conversations.delete(conversation) else RoadmapEnd.NotWritten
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

    private fun marks(roadmap: String, step: String) = events { call ->
        val input = """{"treeId":"$roadmap","nodeId":"$step","status":"complete"}"""
        val message = """{"role":"assistant","parts":[{"toolCall":{"id":"one","name":"set_progress","input":$input}}],"carry":"wm-carry.v1.one"}"""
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

            store.deletes = false
            assertEquals(false, coach.delete(first))
            store.isKnown = false
            assertEquals(false, coach.delete(first))
            assertEquals(listOf(third, second, first), titles())

            store.deletes = true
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
