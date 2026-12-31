package works.windmill.app.account

import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.BrokenStores
import works.windmill.app.ai.AiPasses
import works.windmill.app.ai.AllowanceReader
import works.windmill.app.ai.PlayedAiService
import works.windmill.app.phoneDevice
import works.windmill.core.AccountProgress
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.shell.KnownPlan
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.Session
import works.windmill.system.SessionVault

// What is known of a plan while two services answer for it, each in its own time.
class PlanKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    // The account says what the plan is, and the AI service what is left of it. A test may hold either answer back.
    private class Server(val doors: PlayedAiService = PlayedAiService()) : Network by doors {
        var plan: suspend () -> ServiceAnswer? = { null }
        var left: suspend () -> ServiceAnswer? = { null }
        var plansAsked = 0

        override suspend fun send(request: ServiceRequest): ServiceAnswer? = when (request.path) {
            "/v1/subscription" -> {
                plansAsked += 1
                plan()
            }
            "/v1/allowance" -> left()
            else -> doors.send(request)
        }
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    // John Doe is signed in, and the phone keeps the session of Jane Doe as well.
    private inner class App(val server: Server, private val scope: CoroutineScope) {
        private val phone = phoneDevice(folder.root)
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        private val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), { }, { }, scope)
        val told = mutableListOf<AppEvent>()
        private val passes = AiPasses(phone, phone.Lane(), server, vault, told::add, scope)
        val plans = PlanKeeper(vault, AccountDoors(server, told::add), AllowanceReader(server, passes, told::add), phone::now)

        suspend fun begin() {
            assertTrue(account.signIn(OpenedSession("John Doe", Credential("session of John Doe"), name = "John", email = "john@example.com")))
            settle()
            assertEquals(AccountProgress.Rests, account.progress)
            assertTrue(vault.keep(Session("Jane Doe", Credential("session of Jane Doe"))))
        }

        private suspend fun settle() {
            val own = scope.coroutineContext.job.children.toList()
            own.forEach { it.join() }
            if (own.isNotEmpty()) settle()
        }

        fun known(person: Person) = when (val plan = plans.known(person)) {
            KnownPlan.Loading -> "loading"
            KnownPlan.Unread -> "unread"
            KnownPlan.NewerAppAlone -> "for a newer app"
            is KnownPlan.Read -> listOfNotNull(
                plan.seen.standing::class.simpleName,
                "runs free".takeIf { plan.seen.runsFree },
                plan.left?.let { "${it.remaining.amount.toDouble()} left" },
            ).joinToString()
        }
    }

    private val john = Person("John Doe", name = "John", email = "john@example.com", isPaused = false)
    private val jane = Person("Jane Doe", name = "Jane", email = "jane@example.com", isPaused = false)

    private fun played(uses: suspend CoroutineScope.(App) -> Unit) = runBlocking {
        val app = App(Server(), this)
        app.begin()
        uses(app)
    }

    private suspend fun waitUntil(isSo: () -> Boolean) {
        while (!isSo()) delay(10)
    }

    private fun answer(body: String) = ServiceAnswer(200, body.toByteArray())

    private fun held(state: String): ServiceAnswer {
        val days = """"currentPeriod":{"start":1000,"end":4000000000000},"accessUntil":null,"nextChargeAt":null,"endedAt":null,"endReason":null"""
        val governing = """{"store":"play_store","state":"$state","autoRenew":true,"nextCharge":null,$days}"""

        return answer("""{"windmillOne":true,"environment":"production","governing":$governing,"others":[]}""")
    }

    private fun left(tier: String, remaining: String): ServiceAnswer {
        val counted = """"tier":"$tier","period":"billing_period","limit":"7","used":"0","reserved":"0","remaining":"$remaining""""
        val capabilities = """{"text":{"large":"large","medium":"medium","small":"small"},"transcription":true}"""

        return answer("""{$counted,"resetsAt":null,"budgetResetsAt":null,"code":"ok","capabilities":$capabilities}""")
    }

    @Test
    fun `the plan waits for nobody who says what is left, and stands while it is read anew`() = played { app ->
        val left = CompletableDeferred<ServiceAnswer>()
        app.server.plan = { held("active") }
        app.server.left = { left.await() }
        val reading = launch { app.plans.readWithAllowance(john) }
        waitUntil { app.known(john) != "loading" }
        assertEquals("Renews", app.known(john))

        left.complete(left("one", remaining = "5"))
        reading.join()
        assertEquals("Renews, 5.0 left", app.known(john))
        assertEquals(listOf("pass for session of John Doe"), app.server.doors.asked)

        val anew = CompletableDeferred<ServiceAnswer>()
        app.server.plan = { anew.await() }
        val readingAnew = launch { app.plans.read(john) }
        waitUntil { app.server.plansAsked == 2 }
        assertEquals("Renews, 5.0 left", app.known(john))

        anew.complete(held("paused"))
        readingAnew.join()
        assertEquals("Paused, 5.0 left", app.known(john))
        assertEquals(emptyList<AppEvent>(), app.told)
    }

    @Test
    fun `nothing of the one stands for the other, whatever is answered late`() = played { app ->
        val johns = CompletableDeferred<ServiceAnswer>()
        app.server.plan = { held("active") }
        app.server.left = { johns.await() }
        val reading = launch { app.plans.readWithAllowance(john) }
        waitUntil { app.known(john) == "Renews" }

        val janes = CompletableDeferred<ServiceAnswer>()
        app.server.plan = { janes.await() }
        val readingJanes = launch { app.plans.read(jane) }
        waitUntil { app.server.plansAsked == 2 }
        assertEquals("loading" to "loading", app.known(john) to app.known(jane))

        janes.complete(held("paused"))
        readingJanes.join()
        johns.complete(left("one", remaining = "5"))
        reading.join()
        assertEquals("loading" to "Paused", app.known(john) to app.known(jane))
    }

    @Test
    fun `whoever leaves takes along what was left to them`() = played { app ->
        app.server.plan = { held("active") }
        app.server.left = { left("one", remaining = "5") }
        app.plans.readWithAllowance(john)
        assertEquals("Renews, 5.0 left", app.known(john))

        app.plans.forget()
        assertEquals("loading", app.known(john))
        app.plans.read(john)
        assertEquals("Renews", app.known(john))
    }

    @Test
    fun `the AI service alone says that a plan without its payment runs free, and is reported where it does not answer`() = played { app ->
        app.server.plan = { held("grace") }
        app.server.left = { left("free", remaining = "1") }
        app.plans.readWithAllowance(john)
        assertEquals("PaymentFails, runs free, 1.0 left", app.known(john))
        assertEquals(emptyList<AppEvent>(), app.told)

        app.server.left = { ServiceAnswer(500, ByteArray(0)) }
        app.plans.readWithAllowance(john)
        assertEquals("PaymentFails", app.known(john))
        val failed = app.told.filterIsInstance<AppEvent.ApiRequestFailed>().map { it.operation to it.failure }
        assertEquals(listOf(ApiOperation.READ_ALLOWANCE to ApiFailure.HTTP), failed)
    }
}
