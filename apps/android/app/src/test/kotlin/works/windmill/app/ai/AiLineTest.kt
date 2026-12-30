package works.windmill.app.ai

import java.io.File
import java.util.concurrent.TimeUnit
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.BrokenStores
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.OpenedSession
import works.windmill.app.phoneDevice
import works.windmill.core.AccountProgress
import works.windmill.core.AiFeature
import works.windmill.core.CallNext
import works.windmill.core.CallOver
import works.windmill.core.CallStop
import works.windmill.core.LeaveAnswer
import works.windmill.core.PassUse
import works.windmill.system.Credential
import works.windmill.system.Seal
import works.windmill.system.SessionVault

class AiLineTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private inner class App(private val root: File, private val server: PlayedAiService, private val scope: CoroutineScope) {
        private val phone = phoneDevice(root)
        private val lane = phone.Lane()
        private val vault = SessionVault({ File(root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val answers = AiAnswersKeeper(phone, lane, server, vault, { }, scope)
        private val passes = AiPasses(phone, lane, server, vault, { }, scope)
        private val line = AiLine(phone, lane, server, passes, scope)
        private val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), { }, ::rested, scope)
        val words = mutableListOf<String>()

        private fun rested() {
            answers.readAgain()
            line.letGoOfOthers()
        }

        suspend fun asks(account: String? = null): CallOver? {
            val usage = PassUse(account, "gym-coach", 1uL)
            val call = line.begin(usage, AiFeature.COACH, "gym-coach", """{"question":"Big task"}""")

            return line.carry(checkNotNull(call), words::add)
        }

        // Whether an answer is over within so long.
        suspend fun isAnswered(longest: Duration): Boolean {
            val usage = PassUse(account = null, "gym-coach", 1uL)
            val call = checkNotNull(line.begin(usage, AiFeature.COACH, "gym-coach", """{"question":"Big task"}"""))
            val way = AiWay(server, passes)

            val pass = way.findPass(usage, expired = null, longest = 30.seconds) as Passed.Ready
            lane.ask { call.next() }
            lane.ask { call.hearPass(pass.pass.number(), refusal = null) }
            val sends = lane.ask { call.next() }.next as CallNext.Sends
            return way.isAnswered(sends.request, longest, Unread)
        }

        suspend fun signsIn(name: String) {
            assertTrue(account.signIn(OpenedSession(name, Credential(name), name = "", email = "john@example.com")))
            settles()
        }

        // Nobody waits here for a question that is under way.
        suspend fun signsOut(name: String) {
            val leaving = scope.launch { account.askToLeave(name) }
            withTimeout(30_000) {
                while (account.progress !is AccountProgress.AsksToLeave) delay(20)
            }
            account.answer(LeaveAnswer.KEEP)
            leaving.join()
        }

        suspend fun settles() {
            val own = scope.coroutineContext.job.children.toList()
            own.forEach { it.join() }
            if (own.isNotEmpty()) settles()
        }
    }

    private object Unread : AnswerReader {
        override suspend fun begin(status: UShort, contentType: String) = Unit

        override suspend fun hear(bytes: ByteArray) = false
    }

    private fun isAnswered(over: CallOver?) = over is CallOver.Answered && over.stop == CallStop.COMPLETED

    @Test
    fun `nothing goes to any door before Coach is turned on, and then a question goes through each of them once`() = runBlocking {
        val server = PlayedAiService().apply { says += listOf(whole(), whole()) }
        val app = App(folder.root, server, this)
        assertEquals(CallOver.TurnedOff, app.asks())
        assertEquals(emptyList<String>(), server.asked)

        app.answers.turn(AiFeature.COACH, isOn = true)
        assertTrue(isAnswered(app.asks()))
        assertEquals(listOf("installation", "pass for the phone", "text?label=gym-coach under pass-1"), server.asked)
        assertEquals(listOf("""{"question":"Big task"}"""), server.bodies)
        assertEquals(listOf("Done"), app.words)

        assertTrue(isAnswered(app.asks()))
        assertEquals("text?label=gym-coach under pass-1", server.asked.last())
        assertEquals(4, server.asked.size)
        assertEquals(0, server.openStreams)
    }

    @Test
    fun `a phone whose answers are lost asks no door`() = runBlocking {
        val server = PlayedAiService()
        // Whatever it still does beside that is over before its file goes.
        coroutineScope { App(folder.root, server, this).answers.turn(AiFeature.COACH, isOn = true) }
        folder.root.walk().filter { it.name.startsWith("phone") && it.isFile }.forEach { it.writeText("no database") }

        assertEquals(CallOver.TurnedOff, App(folder.root, server, this).asks())
        assertEquals(emptyList<String>(), server.asked)
    }

    @Test
    fun `Coach turned off while its pass is on the way sends no word`() = runBlocking {
        val server = PlayedAiService()
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)
        server.beforePass = { app.answers.turn(AiFeature.COACH, isOn = false) }

        assertEquals(CallOver.TurnedOff, app.asks())
        assertEquals(listOf("installation", "pass for the phone"), server.asked)
        assertEquals(emptyList<String>(), server.bodies)
    }

    @Test
    fun `an answer that breaks off goes on after its last event, and what comes twice is shown once`() = runBlocking {
        val server = PlayedAiService()
        server.says += events { started(it) + text(2, "Big ") + "id: 3\nevent: te" }
        server.says += events { text(2, "Big ") + text(3, "task") + text(3, "task") + text(2, "Big ") + ended(4) }
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)

        assertTrue(isAnswered(app.asks()))
        assertEquals("Big task", app.words.joinToString(""))
        assertEquals(listOf("text?label=gym-coach under pass-1", "result?after=2 under pass-1"), server.asked.takeLast(2))
        assertEquals(1, server.bodies.size)
    }

    @Test
    fun `the last event ends a question, though the service leaves the connection open`() = runBlocking {
        val server = PlayedAiService().apply { says += whole(isLeftOpen = true) }
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)

        assertTrue(isAnswered(withTimeout(30_000) { app.asks() }))
        assertEquals(0, server.openStreams)
    }

    @Test
    fun `an answer that takes longer than it may is told from one that broke off, and its connection is closed`() = runBlocking {
        val server = PlayedAiService()
        server.says += List(2) { events(isLeftOpen = it == 1) { call -> started(call) + text(2, "Big") } }
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)

        assertEquals(listOf(true, false), listOf(app.isAnswered(30.seconds), app.isAnswered(200.milliseconds)))
        assertEquals(0, server.openStreams)
    }

    @Test
    fun `whoever stops a question closes its connection`() = runBlocking {
        val server = PlayedAiService()
        server.says += events(isLeftOpen = true) { started(it) + text(2, "Big") }
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)

        val asks = launch { app.asks() }
        while (app.words.isEmpty()) delay(10)
        assertEquals(1, server.openStreams)
        asks.cancelAndJoin()
        assertEquals(0, server.openStreams)
    }

    @Test
    fun `a sign-out closes the connection of a question that is under way`() = runBlocking {
        val server = PlayedAiService()
        server.says += events(isLeftOpen = true) { started(it) + text(2, "Big") }
        val app = App(folder.root, server, this)
        app.signsIn("John Doe")
        app.answers.turn(AiFeature.COACH, isOn = true)

        val asks = async { app.asks("John Doe") }
        while (app.words.isEmpty()) delay(10)
        app.signsOut("John Doe")
        assertEquals(null, withTimeout(30_000) { asks.await() })
        assertEquals(0, server.openStreams)

        assertEquals(CallOver.TurnedOff, app.asks("John Doe"))
        assertEquals(listOf("pass for John Doe", "text?label=gym-coach under pass-1"), server.asked)
    }

    @Test
    fun `two first questions at once share one installation, one pass and one renewal`() = runBlocking {
        val server = PlayedAiService()
        server.says += List(2) { refusal(401, "pass_expired") } + List(2) { whole() }
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)

        val overs = List(2) { async { app.asks() } }.awaitAll()
        assertTrue(overs.all(::isAnswered))
        val expected = listOf("installation", "pass for the phone") +
            List(2) { "text?label=gym-coach under pass-1" } + "pass for the phone" + List(2) { "text?label=gym-coach under pass-2" }
        assertEquals(expected.sorted(), server.asked.sorted())
    }

    @Test
    fun `an allowance that is used up is asked for under a new pass the next time`() = runBlocking {
        val server = PlayedAiService()
        server.says += listOf(refusal(429, "subject_exhausted"), whole())
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)

        assertEquals(CallOver.Refused("subject_exhausted"), app.asks())
        assertTrue(isAnswered(app.asks()))
        assertEquals(listOf("pass for the phone", "text?label=gym-coach under pass-2"), server.asked.takeLast(2))
    }

    @Test
    fun `a pass that is refused ends the question and says why`() = runBlocking {
        val server = PlayedAiService().apply { passRefused = PassRefused(401, "invalid_installation") }
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)

        assertEquals(CallOver.PassRefused("invalid_installation"), app.asks())
        assertEquals(listOf("installation", "pass for the phone"), server.asked)
        assertEquals(emptyList<String>(), server.bodies)
    }
}
