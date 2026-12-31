package works.windmill.app.ai

import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
import works.windmill.core.AiAnswers
import works.windmill.core.AiAsk
import works.windmill.core.AiChangePlace
import works.windmill.core.AiChoice
import works.windmill.core.AiFeature
import works.windmill.core.AiUse
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.LeaveAnswer
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.SessionVault

class AiAnswersKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    // The account's door, which keeps the answers by credential. The products' services give no answer.
    private class Server : Network {
        val asked = mutableListOf<String>()
        var status = 200
        var before: suspend () -> Unit = { }
        private val held = mutableMapOf<String, Map<String, String>>()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (!request.path.startsWith("/v1/me/")) return null

            val token = checkNotNull(request.credential).token
            val answer = request.body?.let { checkNotNull(Regex("\"answer\":\"(\\w+)\"").find(it)).groupValues[1] }
            asked += listOfNotNull(token, request.method, request.path, answer).joinToString(" ")
            before()
            if (status != 200) return ServiceAnswer(status, ByteArray(0))

            val feature = request.path.substringAfterLast('/')
            val answers = held[token].orEmpty() + listOfNotNull(request.body?.let { feature to it })
            held[token] = answers
            val unasked = """{"answer":"unasked","answeredAt":null}"""
            val told = listOf("coach", "talk", "echoes").joinToString { "\"$it\":${answers[it] ?: unasked}" }
            return ServiceAnswer(200, "{$told}".toByteArray())
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private inner class App(root: File, server: Network, private val scope: CoroutineScope) {
        private val phone = phoneDevice(root)
        private val vault = SessionVault({ File(root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val told = mutableListOf<AppEvent>()
        val ai = AiAnswersKeeper(phone, phone.Lane(), server, vault, told::add, scope)
        private val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), { }, ai::readAgain, scope)

        suspend fun signsIn(name: String) {
            assertTrue(account.signIn(OpenedSession(name, Credential(name), name = "", email = "john@example.com")))
            settles()
            assertEquals(AccountProgress.Rests, account.progress)
        }

        suspend fun signsOut(name: String) {
            val leaving = scope.launch { account.askToLeave(name) }
            withTimeout(30_000) {
                while (account.progress !is AccountProgress.AsksToLeave) delay(20)
            }
            account.answer(LeaveAnswer.KEEP)
            leaving.join()
            settles()
            assertEquals(AccountProgress.Rests, account.progress)
        }

        suspend fun settles() {
            val own = scope.coroutineContext.job.children.toList()
            own.forEach { it.join() }
            if (own.isNotEmpty()) settles()
        }

        suspend fun losesItsCredential(account: String) = vault.end(account)
    }

    private val echoes = AiAsk(AiFeature.ECHOES, isBlocking = true)
    private val nothingOn = AiAnswers("John Doe", isCoachOn = false, isTalkOn = false, isEchoesOn = false, journalAsk = echoes)
    private val coachOn = nothingOn.copy(isCoachOn = true)
    private val coach = AiAsk(AiFeature.COACH, isBlocking = false)

    @Test
    fun `Coach asks until it is turned on, and nothing leaves the phone of somebody signed out`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this)
        assertEquals(coach, app.ai.ask(AiUse.SEND_TO_COACH))
        app.ai.shown(coach)
        assertTrue(app.ai.choose(AiUse.SEND_TO_COACH, coach, AiChoice.NOT_NOW))
        assertEquals(coach, app.ai.ask(AiUse.SEND_TO_COACH))

        assertTrue(app.ai.choose(AiUse.SEND_TO_COACH, coach, AiChoice.TURN_ON))
        app.settles()
        assertEquals(null, app.ai.ask(AiUse.SEND_TO_COACH))
        assertEquals(coachOn.copy(account = null), app.ai.answers)
        assertEquals(emptyList<String>(), server.asked)
        assertEquals(coachOn.copy(account = null), App(folder.root, server, this).also { it.ai.readAgain() }.apply { settles() }.ai.answers)

        val expected = listOf(
            AppEvent.AiConsentShown(AiFeature.COACH),
            AppEvent.AiConsentAnswered(AiFeature.COACH, AiChoice.NOT_NOW),
            AppEvent.AiConsentAnswered(AiFeature.COACH, AiChoice.TURN_ON),
            AppEvent.AiConsentChanged(AiFeature.COACH, isOn = true, AiChangePlace.ASK),
        )
        assertEquals(expected, app.told)
    }

    @Test
    fun `an answer on one phone is on the other as soon as that one reads the account again`() = runBlocking {
        val server = Server()
        val first = App(folder.newFolder("first"), server, this).apply { signsIn("John Doe") }
        val second = App(folder.newFolder("second"), server, this).apply { signsIn("John Doe") }
        server.asked.clear()

        assertTrue(first.ai.turn(AiFeature.COACH, isOn = true))
        first.settles()
        assertEquals(listOf("John Doe PUT /v1/me/ai-services/coach on"), server.asked)
        assertEquals(nothingOn, second.ai.answers)

        second.ai.readAgain()
        second.settles()
        assertEquals(coachOn, second.ai.answers)
        assertEquals(listOf(AppEvent.AiConsentChanged(AiFeature.COACH, isOn = true, AiChangePlace.SETTINGS)), first.told)
    }

    @Test
    fun `what waited for one person is let go as another signs in, who is asked for themselves`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this)
        app.signsIn("John Doe")
        server.status = 503
        app.ai.turn(AiFeature.COACH, isOn = true)
        app.settles()
        app.signsOut("John Doe")
        assertEquals(coachOn.copy(account = null), app.ai.answers)

        server.status = 200
        server.asked.clear()
        app.told.clear()
        app.signsIn("Jane Doe")
        assertEquals(nothingOn.copy(account = "Jane Doe"), app.ai.answers)
        assertEquals(listOf("Jane Doe GET /v1/me/ai-services"), server.asked)
        assertEquals(listOf<AppEvent>(AppEvent.AiConsentDropped(AiFeature.COACH)), app.told)
    }

    @Test
    fun `a door that fails is told and left alone until the network is back`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this).apply { signsIn("John Doe") }
        server.status = 503
        server.asked.clear()

        assertTrue(app.ai.turn(AiFeature.TALK, isOn = true))
        app.settles()
        assertEquals(listOf("John Doe PUT /v1/me/ai-services/talk on"), server.asked)
        val failed = app.told.filterIsInstance<AppEvent.ApiRequestFailed>().map { Triple(it.operation, it.failure, it.status) }
        assertEquals(listOf(Triple(ApiOperation.WRITE_AI_ANSWER, ApiFailure.HTTP, 503.toUShort())), failed)

        server.status = 200
        app.ai.readAgain()
        app.settles()
        val expected = listOf("John Doe GET /v1/me/ai-services", "John Doe PUT /v1/me/ai-services/talk on")
        assertEquals(expected, server.asked.drop(1))
    }

    @Test
    fun `an answer the account will not take stands on this phone and says so, until it is given again`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this).apply { signsIn("John Doe") }
        app.ai.turn(AiFeature.COACH, isOn = true)
        app.settles()
        assertEquals(emptyList<AiFeature>(), app.ai.refused)

        server.status = 400
        app.ai.turn(AiFeature.COACH, isOn = false)
        app.settles()
        assertEquals(nothingOn, app.ai.answers)
        assertEquals(listOf(AiFeature.COACH), app.ai.refused)

        server.status = 200
        app.ai.turn(AiFeature.COACH, isOn = true)
        app.settles()
        assertEquals(emptyList<AiFeature>(), app.ai.refused)
    }

    @Test
    fun `whoever signs in while their answers cannot be read is asked again, until their yes is here`() = runBlocking {
        val server = Server()
        val first = App(folder.newFolder("first"), server, this).apply { signsIn("John Doe") }
        first.ai.turn(AiFeature.COACH, isOn = true)
        first.settles()

        server.status = 503
        val second = App(folder.newFolder("second"), server, this).apply { signsIn("John Doe") }
        assertEquals(coach, second.ai.ask(AiUse.SEND_TO_COACH))
        assertEquals(nothingOn, second.ai.answers)

        server.status = 200
        second.ai.readAgain()
        second.settles()
        assertEquals(null, second.ai.ask(AiUse.SEND_TO_COACH))
        assertEquals(coachOn, second.ai.answers)
    }

    @Test
    fun `nothing is asked for a person whose credential is gone`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this).apply { signsIn("John Doe") }
        app.losesItsCredential("John Doe")
        server.asked.clear()

        app.ai.turn(AiFeature.COACH, isOn = true)
        app.ai.readAgain()
        app.settles()
        assertEquals(emptyList<String>(), server.asked)
        assertEquals(coachOn, app.ai.answers)
    }

    @Test
    fun `the door is asked one thing at a time, and what changed meanwhile is sent after it`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this).apply { signsIn("John Doe") }
        server.asked.clear()
        val isAsked = CompletableDeferred<Unit>()
        val answers = CompletableDeferred<Unit>()
        server.before = {
            isAsked.complete(Unit)
            answers.await()
        }

        app.ai.turn(AiFeature.COACH, isOn = true)
        isAsked.await()
        app.ai.turn(AiFeature.COACH, isOn = false)
        app.ai.readAgain()
        delay(300)
        assertEquals(listOf("John Doe PUT /v1/me/ai-services/coach on"), server.asked)

        answers.complete(Unit)
        app.settles()
        val after = listOf("John Doe GET /v1/me/ai-services", "John Doe PUT /v1/me/ai-services/coach off")
        assertEquals(after, server.asked.drop(1))
        assertEquals(nothingOn, app.ai.answers)
    }

    @Test
    fun `a file that does not open turns nothing on, and the question stays`() = runBlocking {
        val root = folder.root
        val reports = mutableListOf<String>()
        val phone = phoneDevice(root) { reports += it.call }
        File(root, "backed_up/stores/phone").mkdirs()
        File(root, "backed_up/stores/phone/phone.db").writeText("Original entity ".repeat(100))
        val vault = SessionVault({ File(root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val told = mutableListOf<AppEvent>()
        val ai = AiAnswersKeeper(phone, phone.Lane(), Server(), vault, told::add, this)

        assertEquals(coach, ai.ask(AiUse.SEND_TO_COACH))
        assertFalse(ai.choose(AiUse.SEND_TO_COACH, coach, AiChoice.TURN_ON))
        assertEquals(null, ai.answers)
        assertEquals(coach, ai.ask(AiUse.SEND_TO_COACH))
        assertEquals(listOf<AppEvent>(AppEvent.AiConsentAnswered(AiFeature.COACH, AiChoice.TURN_ON)), told)
        assertEquals(setOf("phone.open"), reports.toSet())
    }

    @Test
    fun `whoever leaves the question while Turn on is written has turned it on all the same`() = runBlocking {
        val app = App(folder.root, Server(), this)
        val leaving = launch { app.ai.choose(AiUse.SEND_TO_COACH, coach, AiChoice.TURN_ON) }
        yield()
        leaving.cancel()
        app.settles()

        assertEquals(coachOn.copy(account = null), app.ai.answers)
        assertTrue(AppEvent.AiConsentChanged(AiFeature.COACH, isOn = true, AiChangePlace.ASK) in app.told)
    }
}
