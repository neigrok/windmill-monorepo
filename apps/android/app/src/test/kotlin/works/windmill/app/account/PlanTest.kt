package works.windmill.app.account

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import java.io.File
import java.time.Instant
import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import works.windmill.app.ArrivalKeeper
import works.windmill.app.BrokenStores
import works.windmill.app.NoTraining
import works.windmill.app.Page
import works.windmill.app.Pages
import works.windmill.app.StoredArrival
import works.windmill.app.StoredJournal
import works.windmill.app.UpdateKeeper
import works.windmill.app.Windmill
import works.windmill.app.ai.AiPasses
import works.windmill.app.ai.AllowanceReader
import works.windmill.app.ai.PlayedAiService
import works.windmill.app.person
import works.windmill.app.phoneDevice
import works.windmill.app.remembersNothing
import works.windmill.app.syncing.Driver
import works.windmill.core.AccountProgress
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.Heard
import works.windmill.pictures.waitUntilSo
import works.windmill.shell.KnownPlan
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.SessionVault

// The plan as its person reads it in You and on its page, over the app's own files.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class PlanTest {
    @get:Rule
    val folder = TemporaryFolder()

    // What the account says of the plan, and the AI service of what is left, with the pass that each was asked under.
    private class Server(private val doors: PlayedAiService = PlayedAiService()) : Network by doors {
        var plan: suspend () -> ServiceAnswer? = { null }
        var left = "0"
        val passes = mutableListOf<String?>()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? = when (request.path) {
            "/v1/subscription" -> plan()
            "/v1/allowance" -> {
                passes += request.credential?.token
                val named = """"tier":"one","period":"billing_period","limit":"7","used":"0","reserved":"0","remaining":"$left""""
                val capabilities = """{"text":{"large":"large","medium":"medium","small":"small"},"transcription":true}"""
                ServiceAnswer(200, """{$named,"resetsAt":null,"budgetResetsAt":null,"code":"ok","capabilities":$capabilities}""".toByteArray())
            }
            else -> doors.send(request)
        }
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private inner class App(scope: CoroutineScope) {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        val server = Server()
        val told = mutableListOf<AppEvent>()
        private val phone = phoneDevice(folder.root)
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), { }, { }, scope)
        private val doors = AccountDoors(server, told::add)
        val signIn = SignInKeeper(doors, account, UpdateKeeper(phone, NoTraining(), { }, scope), ArrivalKeeper(StoredArrival(phone), { }, scope), { }, scope)
        val plans = PlanKeeper(vault, doors, AllowanceReader(server, AiPasses(phone, phone.Lane(), server, vault, told::add, scope), told::add), phone::now)

        // The services take no session of theirs any more.
        val driver = Driver(phone, server, { Holding.Nothing }, { }, scope)
        val remembered = remembersNothing()

        // The services are asked for something once there is a change to send.
        suspend fun writes(words: String) = checkNotNull(StoredJournal(phone).read()).save(LocalDate.parse("2026-01-01"), words, over = "")
    }

    // John Doe is signed in and stands in You.
    private fun played(plan: suspend () -> ServiceAnswer?, uses: ComposeUiTest.(App, Pages, CoroutineScope) -> Unit) = runEmptyComposeUiTest {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val app = App(scope)
        app.server.plan = plan
        scope.launch {
            app.account.resume()
            app.account.signIn(OpenedSession("John Doe", Credential("session of John Doe"), name = "John", email = "john@example.com"))
        }
        waitUntilSo { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }

        val pages = Pages(Page.You)
        app.activity.get().setContent { Windmill(pages, app.remembered, {}, {}, {}, signIn = app.signIn, plans = app.plans) }
        uses(app, pages, scope)
        scope.cancel()
        app.activity.close()
    }

    private fun ComposeUiTest.count(words: String) = onAllNodes(hasText(words)).fetchSemanticsNodes().size

    private fun ComposeUiTest.waitFor(words: String) {
        waitUntilSo { count(words) == 1 }
        waitForIdle()
    }

    private fun ComposeUiTest.tap(words: String) {
        waitFor(words)
        onNode(hasText(words) and hasClickAction()).performClick()
        waitForIdle()
    }

    private fun held(renews: Boolean): ServiceAnswer {
        val end = Instant.parse("2030-10-23T12:00:00Z").toEpochMilli()
        val days = """"currentPeriod":{"start":1000,"end":$end},"accessUntil":null,"nextChargeAt":null,"endedAt":null,"endReason":null"""
        val governing = """{"store":"play_store","state":"active","autoRenew":$renews,"nextCharge":null,$days}"""

        return ServiceAnswer(200, """{"windmillOne":true,"environment":"production","governing":$governing,"others":[]}""".toByteArray())
    }

    @Test
    fun `the plan is said in You and on its page, and anew to whoever comes back from a shop`() = played({ held(renews = true) }) { app, pages, _ ->
        app.server.left = "5"
        tap("Windmill One is on")
        waitFor("Oct 23, 2030")
        waitFor("\$5.00 of \$7.00")
        waitFor("Google Play")

        // What is left is asked for under a pass that knows of the plan they have now.
        app.activity.pause().stop()
        app.server.plan = { held(renews = false) }
        app.server.left = "1"
        app.activity.restart().resume()
        waitFor("Ends Oct 23, 2030")
        waitFor("\$1.00 of \$7.00")
        assertEquals(listOf<String?>("pass-1", "pass-2"), app.server.passes)

        runOnIdle { pages.back() }
        waitFor("John")
        waitFor("Ends Oct 23, 2030")
        assertEquals(emptyList<AppEvent>(), app.told)
    }

    @Test
    fun `an answer that did not come is asked for again, and one that a newer app alone reads is not`() = played({ null }) { app, _, _ ->
        waitFor("Couldn’t load")
        tap("Plan")
        waitFor("Couldn’t load your plan")

        val answer = CompletableDeferred<ServiceAnswer>()
        app.server.plan = { answer.await() }
        tap("Try again")
        waitFor("Loading…")
        assertEquals(0, count("Couldn’t load your plan") + count("Try again"))

        answer.complete(ServiceAnswer(426, ByteArray(0)))
        waitFor("Update Windmill to see your plan.")
        assertEquals(0, count("Try again"))
        val failed = app.told.filterIsInstance<AppEvent.ApiRequestFailed>().map { it.operation to it.failure }.toSet()
        assertEquals(setOf(ApiOperation.READ_SUBSCRIPTION to ApiFailure.TRANSPORT, ApiOperation.READ_SUBSCRIPTION to ApiFailure.HTTP), failed)
    }

    @Test
    fun `a plan is shown to nobody but whoever holds it, for as long as they are signed in`() = played({ held(renews = true) }) { app, pages, scope ->
        tap("Windmill One is on")
        waitFor("Active")
        val john = checkNotNull(app.account.person)
        val jane = Person("Jane Doe", name = "Jane", email = "jane@example.com", isPaused = false)

        // The answer for the one is on its way as the other comes.
        val answer = CompletableDeferred<ServiceAnswer>()
        app.server.plan = { answer.await() }
        val reading = scope.launch { app.plans.read(john) }
        scope.launch { app.plans.read(jane) }
        waitUntilSo { app.plans.known(jane) == KnownPlan.Unread }
        answer.complete(held(renews = true))
        waitUntilSo { reading.isCompleted }
        assertEquals(KnownPlan.Loading to KnownPlan.Unread, app.plans.known(john) to app.plans.known(jane))

        // Whose session has ended goes back to You, and signs in again there.
        runBlocking { app.writes("Big task") }
        runOnIdle {
            app.driver.start()
            app.driver.hear(Heard.InFront)
        }
        waitUntilSo { app.account.person?.isPaused == true }
        waitFor("Sign in again")
        assertEquals(listOf<Page>(Page.You), pages.all.toList())
        assertEquals(0, count("Plan") + count("Windmill One is on"))
    }
}
