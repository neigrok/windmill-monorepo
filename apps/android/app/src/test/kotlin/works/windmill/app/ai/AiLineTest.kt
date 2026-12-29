package works.windmill.app.ai

import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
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
import works.windmill.app.phoneDevice
import works.windmill.core.AccountProgress
import works.windmill.core.AiFeature
import works.windmill.core.CallOver
import works.windmill.core.CallStop
import works.windmill.core.LeaveAnswer
import works.windmill.core.PassUse
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.ServiceStream
import works.windmill.system.Session
import works.windmill.system.SessionVault
import works.windmill.system.StreamedRequest
import works.windmill.system.StreamingNetwork

class AiLineTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    // What the service says to one request. One that stays open says nothing more and does not end.
    private class Said(val status: Int, val contentType: String, val isLeftOpen: Boolean = false, val body: (callId: String) -> String)

    // Every door of ours that a question goes through, each request counted by what it asks for and who asks.
    private class Server : Network, StreamingNetwork {
        val asked = mutableListOf<String>()
        val bodies = mutableListOf<String>()
        val says = ArrayDeque<Said>()
        var openStreams = 0
        var refusesPasses = false
        var beforePass: suspend () -> Unit = { }
        private var passes = 0

        override suspend fun send(request: ServiceRequest): ServiceAnswer? = when (request.path) {
            "/v1/ai/installations" -> {
                asked += "installation"
                answer(201, """{"allowance":null,"bound":false,"credential":"${"i".repeat(43)}"}""")
            }
            "/v1/ai/passes" -> {
                asked += "pass for ${request.credential?.token ?: "the phone"}"
                passes += 1
                val pass = "pass-$passes"
                beforePass()
                if (refusesPasses) {
                    answer(401, """{"error":"No.","code":"invalid_installation"}""")
                } else {
                    answer(200, """{"expiresIn":600000,"pass":"$pass"}""")
                }
            }
            "/v1/me/ai-services" -> answer(200, """{"coach":$UNASKED,"talk":$UNASKED,"echoes":$UNASKED}""")
            else -> null
        }

        override suspend fun <Made> stream(request: StreamedRequest, read: suspend (ServiceStream) -> Made): Made {
            val (call, rest) = checkNotNull(Regex("/v1/calls/([^/]+)/(.*)").matchEntire(request.path)).destructured
            asked += "$rest under ${request.credential.token}"
            request.body?.let { bodies += it.bytes.decodeToString() }

            val said = says.removeFirst()
            val left = ArrayDeque(listOf(said.body(call).toByteArray()))
            openStreams += 1
            try {
                return read(
                    object : ServiceStream {
                        override val status = said.status
                        override val contentType = said.contentType

                        override suspend fun next(): ByteArray? =
                            left.removeFirstOrNull() ?: if (said.isLeftOpen) awaitCancellation() else null
                    },
                )
            } finally {
                openStreams -= 1
            }
        }

        private fun answer(status: Int, body: String) = ServiceAnswer(status, body.toByteArray())

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null

        private companion object {
            const val UNASKED = """{"answer":"unasked","answeredAt":null}"""
        }
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private inner class App(private val root: File, server: Server, private val scope: CoroutineScope) {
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
            val begun = lane.ask { it.beginAiCall(usage, AiFeature.COACH, "gym-coach", """{"question":"Big task"}""") }

            return line.carry(checkNotNull(begun.call), words::add)
        }

        suspend fun signsIn(name: String) {
            assertTrue(account.signIn(Session(name, Credential(name), name = "", email = "john@example.com")))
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

    private fun event(id: Int, name: String, data: String) = "id: $id\nevent: $name\ndata: $data\n\n"

    private fun started(call: String) = event(1, "started", """{"callId":"$call","served":"small","maxTokens":100}""")

    private fun text(id: Int, words: String) = event(id, "text", """{"delta":"$words"}""")

    private fun ended(id: Int): String {
        val message = """{"role":"assistant","parts":[{"text":"Done"}],"carry":"wm-carry.v1.one"}"""
        return event(id, "ended", """{"stop":"completed","message":$message,"charged":"0.01","allowance":null}""")
    }

    private fun events(isLeftOpen: Boolean = false, body: (String) -> String) = Said(200, "text/event-stream", isLeftOpen, body)

    private fun refusal(status: Int, code: String) = Said(status, "application/json") { """{"code":"$code","allowance":null}""" }

    private fun whole(isLeftOpen: Boolean = false) = events(isLeftOpen) { started(it) + text(2, "Done") + ended(3) }

    private fun isAnswered(over: CallOver?) = over is CallOver.Answered && over.stop == CallStop.COMPLETED

    @Test
    fun `nothing goes to any door before Coach is turned on, and then a question goes through each of them once`() = runBlocking {
        val server = Server().apply { says += listOf(whole(), whole()) }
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
        val server = Server()
        App(folder.root, server, this).answers.turn(AiFeature.COACH, isOn = true)
        folder.root.walk().filter { it.name.startsWith("phone") && it.isFile }.forEach { it.writeText("no database") }

        assertEquals(CallOver.TurnedOff, App(folder.root, server, this).asks())
        assertEquals(emptyList<String>(), server.asked)
    }

    @Test
    fun `Coach turned off while its pass is on the way sends no word`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)
        server.beforePass = { app.answers.turn(AiFeature.COACH, isOn = false) }

        assertEquals(CallOver.TurnedOff, app.asks())
        assertEquals(listOf("installation", "pass for the phone"), server.asked)
        assertEquals(emptyList<String>(), server.bodies)
    }

    @Test
    fun `an answer that breaks off goes on after its last event, and what comes twice is shown once`() = runBlocking {
        val server = Server()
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
        val server = Server().apply { says += whole(isLeftOpen = true) }
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)

        assertTrue(isAnswered(withTimeout(30_000) { app.asks() }))
        assertEquals(0, server.openStreams)
    }

    @Test
    fun `whoever stops a question closes its connection`() = runBlocking {
        val server = Server()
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
        val server = Server()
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
        val server = Server()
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
        val server = Server()
        server.says += listOf(refusal(429, "subject_exhausted"), whole())
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)

        assertEquals(CallOver.Refused("subject_exhausted"), app.asks())
        assertTrue(isAnswered(app.asks()))
        assertEquals(listOf("pass for the phone", "text?label=gym-coach under pass-2"), server.asked.takeLast(2))
    }

    @Test
    fun `a pass that is refused ends the question and says why`() = runBlocking {
        val server = Server().apply { refusesPasses = true }
        val app = App(folder.root, server, this)
        app.answers.turn(AiFeature.COACH, isOn = true)

        assertEquals(CallOver.PassRefused("invalid_installation"), app.asks())
        assertEquals(listOf("installation", "pass for the phone"), server.asked)
        assertEquals(emptyList<String>(), server.bodies)
    }
}
