package works.windmill.app.account

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.isEnabled
import androidx.compose.ui.test.isNotEnabled
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import java.io.File
import java.io.IOException
import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.awaitCancellation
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
import works.windmill.app.outside.Way
import works.windmill.app.person
import works.windmill.app.phoneDevice
import works.windmill.app.remembersNothing
import works.windmill.app.syncing.Driver
import works.windmill.core.AccountProgress
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.DeletionStep
import works.windmill.core.Heard
import works.windmill.gym.GymRoom
import works.windmill.journal.JournalRoom
import works.windmill.pictures.waitUntilSo
import works.windmill.roadmap.RoadmapRoom
import works.windmill.shell.Room
import works.windmill.shell.SignInOffer
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Method
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.SessionVault

// The way out for good as a person goes it, over the app's own stores. The products' services do not answer.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class DeletionTest {
    @get:Rule
    val folder = TemporaryFolder()

    // What the account's own doors say to a deletion, to whoever asks for the account, and to whoever asks for their plan.
    private class Server : Network {
        val asked = mutableListOf<Method>()
        val sessions = mutableListOf<Credential?>()
        var closes: suspend () -> ServiceAnswer? = { null }
        var shows: suspend () -> ServiceAnswer? = { null }
        var plan: suspend (Credential?) -> ServiceAnswer? = { NO_PLAN }

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (request.path == "/v1/subscription") return plan(request.credential)
            if (request.path != "/v1/me") return null

            asked += request.method
            sessions += request.credential
            return if (request.method == Method.DELETE) closes() else shows()
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    // The phone's key, which may be out of reach for a while.
    private class FailingSeal : Seal {
        var isInReach = true

        override fun close(bytes: ByteArray) = if (isInReach) bytes else throw IOException()

        override fun open(closed: ByteArray) = if (isInReach) closed else throw IOException()
    }

    // One process of the app, over the files that all of them share.
    private inner class App {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        val server = Server()
        val told = mutableListOf<AppEvent>()
        val seal = FailingSeal()
        private val phone = phoneDevice(folder.root)
        private val vault = SessionVault({ File(folder.root, "sessions") }, seal) { }
        val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), told::add, { }, scope)
        val update = UpdateKeeper(phone, NoTraining(), told::add, scope)
        private val doors = AccountDoors(server, told::add)
        val signIn = SignInKeeper(doors, account, update, ArrivalKeeper(StoredArrival(phone), told::add, scope), told::add, scope)
        val deletion = DeletionKeeper(phone, account, told::add)
        val plans = PlanKeeper(vault, doors, AllowanceReader(server, AiPasses(phone, phone.Lane(), server, vault, told::add, scope), told::add), phone::now)

        // The services take the credential no more, until its person has a new one.
        var isTaken = false
        val driver = Driver(phone, server, { if (isTaken) vault.holding(it) else Holding.Nothing }, { }, scope)
        val remembered = remembersNothing()
        var way by mutableStateOf<Way?>(null)

        fun ends() {
            scope.cancel()
            if (!activity.get().isDestroyed) activity.close()
        }

        // Of the deletion alone, by the step.
        val steps get() = told.filterIsInstance<AppEvent.AccountDelete>().map { it.step }

        fun words(): String = runBlocking { checkNotNull(StoredJournal(phone).read()).words(TODAY) }

        fun writes(words: String) = runBlocking { checkNotNull(StoredJournal(phone).read()).save(TODAY, words, over = words()) }
    }

    // John Doe is signed in and stands in You.
    private fun played(plan: suspend (Credential?) -> ServiceAnswer? = { NO_PLAN }, uses: ComposeUiTest.(App, Pages) -> Unit) = runEmptyComposeUiTest {
        val app = App()
        app.server.plan = plan
        app.scope.launch {
            app.account.resume()
            app.account.signIn(OpenedSession("John Doe", Credential("session of John Doe"), name = "John", email = "john@example.com"))
        }
        waitUntilSo { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }

        val pages = Pages(Page.InRoom(Room.Journal)).apply { open(Page.You) }
        show(app, pages)
        uses(app, pages)
        app.ends()
    }

    // Android ends the app and starts it again, on the page that it kept. The server may not have said yet whether the account
    // is open.
    private fun ComposeUiTest.startsAnew(
        before: App,
        kept: Page,
        isKeyInReach: Boolean = true,
        shown: CompletableDeferred<ServiceAnswer?> = CompletableDeferred(value = null),
        closed: ServiceAnswer? = null,
        uses: ComposeUiTest.(App, Pages) -> Unit,
    ) {
        before.ends()
        val app = App()
        app.seal.isInReach = isKeyInReach
        app.server.shows = { shown.await() }
        app.server.closes = { closed }
        app.scope.launch { app.account.resume() }
        waitUntilSo { if (shown.isCompleted) app.account.progress != null else app.server.asked.isNotEmpty() }

        val pages = Pages(Page.InRoom(Room.Journal)).apply { open(kept) }
        show(app, pages)
        uses(app, pages)
        app.ends()
    }

    private fun ComposeUiTest.show(app: App, pages: Pages) {
        app.activity.get().setContent {
            Windmill(
                pages,
                app.remembered,
                journal = { JournalRoom(it) },
                gym = { GymRoom(it) },
                roadmap = { RoadmapRoom(it) },
                way = app.way,
                signIn = app.signIn,
                deletion = app.deletion,
                plans = app.plans,
            )
        }
        waitForIdle()
    }

    private fun ComposeUiTest.count(what: SemanticsMatcher) = onAllNodes(what).fetchSemanticsNodes().size

    private fun ComposeUiTest.waitFor(what: SemanticsMatcher) {
        waitUntilSo { count(what) == 1 }
        waitForIdle()
    }

    private fun ComposeUiTest.tap(words: String, isAsked: Boolean = false) {
        val button = hasText(words) and hasClickAction() and isEnabled()
        val meant = if (isAsked) button and hasAnyAncestor(isDialog()) else button
        waitFor(meant)
        onNode(meant).performClick()
        waitForIdle()
    }

    private fun ComposeUiTest.openPage() {
        tap("John")
        tap("Delete account")
        waitFor(hasText("Delete your account?"))
        waitFor(hasText("Delete account") and hasClickAction() and isNotEnabled())
        onNode(hasSetTextAction()).performTextReplacement(" John@example.com ")
        waitForIdle()
    }

    private fun ComposeUiTest.deletesAccount() {
        tap("Delete account")
        tap("Delete account", isAsked = true)
    }

    @Test
    fun `an account goes by the second word, with what was never sent, and the page after says until when it comes back`() =
        played { app, pages ->
            app.writes("Big task")
            val setAside = File(folder.root, "left_out/set_aside/gym-1").apply { mkdirs() }
            File(setAside, "gym.db").writeText("Original entity")
            openPage()
            waitFor(hasText("1 change on this phone hasn’t been confirmed by your account. It is deleted too."))
            waitFor(hasText("This phone also keeps a damaged file", substring = true))

            // A newer app is asked for only once this question has its answer.
            tap("Delete account")
            app.update.refuseSignIn()
            waitUntilSo { app.update.isAsked }
            waitForIdle()
            assertEquals(0, count(hasText("Update required")))
            tap("Cancel", isAsked = true)
            tap("Keep working on this phone", isAsked = true)
            assertEquals(emptyList<Method>(), app.server.asked)

            // Whoever has asked the server waits for what comes of it.
            val answer = CompletableDeferred<ServiceAnswer>()
            var plansAsked = 0
            app.server.closes = { answer.await() }
            deletesAccount()
            waitFor(hasText("Deleting…"))
            app.server.plan = { null.also { plansAsked += 1 } }
            app.activity.pause().stop().restart().resume()
            runOnUiThread { app.activity.get().onBackPressedDispatcher.onBackPressed() }
            waitForIdle()
            assertEquals(Page.DeleteAccount, pages.all.last())

            answer.complete(CLOSED)
            waitUntilSo { pages.all.toList() == listOf<Page>(Page.AccountDeleted) }
            waitFor(hasText("Sign in before Feb 14 to bring it back."))
            assertEquals("" to false, app.words() to setAside.exists())
            assertEquals(listOf(Method.DELETE) to 0, app.server.asked to plansAsked)
            assertEquals(listOf(DeletionStep.SHOWN), app.steps)

            tap("Done")
            assertEquals(listOf<Page>(Page.WhereToStart), pages.all.toList())
            assertEquals(null, app.account.closedUntil)
        }

    @Test
    fun `what stands in the way is said as it is, and whoever goes back is signed in as before`() = played { app, pages ->
        openPage()
        deletesAccount()
        waitFor(hasText("Couldn’t delete your account. Check your connection and try again."))

        app.server.closes = { ServiceAnswer(503, ByteArray(0)) }
        tap("Try again")
        waitFor(hasText("Couldn’t delete your account right now. Try again in a moment."))
        app.server.closes = { ServiceAnswer(426, ByteArray(0)) }
        tap("Try again")
        waitFor(hasText("Update Windmill to delete your account."))
        assertEquals(List(3) { Method.DELETE }, app.server.asked)

        // The services are asked for nothing until the account has shown itself.
        app.server.shows = { ServiceAnswer(200, OPEN) }
        runOnIdle { pages.back() }
        waitUntilSo { app.account.progress == AccountProgress.Rests }
        assertEquals(List(3) { Method.DELETE } + Method.GET, app.server.asked)
        assertEquals(false, app.account.person?.isPaused)
        assertEquals(listOf(DeletionStep.SHOWN) + List(3) { DeletionStep.FAILED } + DeletionStep.CANCELLED, app.steps)

        tap("Delete account")
        waitFor(hasText("Delete your account?"))
        assertEquals(0, count(hasText("Update Windmill to delete your account.")))
    }

    @Test
    fun `where nobody says whether the account went its person signs in again to see`() = played { app, pages ->
        openPage()
        app.server.closes = { ServiceAnswer(401, ByteArray(0)) }
        deletesAccount()
        waitFor(hasText("It’s not clear whether your account was deleted. Sign in again to check. If it was, that brings it back."))
        assertEquals(true, app.account.person?.isPaused)

        tap("Sign in again")
        assertEquals(SignInOffer.Again to true, app.signIn.offer to app.signIn.isOffering)
        runOnIdle {
            app.signIn.lowerOffer()
            pages.back()
        }
        tap("Delete account")
        waitFor(hasText("Delete your account?"))
    }

    @Test
    fun `whoever's session ends on the page signs in again before they delete the account`() = played { app, pages ->
        app.writes("Big task")
        app.server.plan = { session -> plan("paddle", renews = true).takeIf { session?.token == "another session" } }
        openPage()
        tap("Delete account")
        runOnIdle {
            app.driver.start()
            app.driver.hear(Heard.InFront)
        }

        waitFor(hasText("Sign in again to delete your account."))
        assertEquals(0, count(isDialog()))
        assertEquals(emptyList<Method>(), app.server.asked)
        waitFor(hasText("Couldn’t load your plan. Any subscription keeps charging until you cancel."))

        runOnIdle { pages.back() }
        tap("Delete account")
        waitFor(hasText("Sign in again to delete your account."))

        app.isTaken = true
        app.scope.launch { app.account.signIn(OpenedSession("John Doe", Credential("another session"), name = "John", email = "john@example.com")) }
        waitFor(hasText("windmill.works keeps charging until you cancel."))
    }

    @Test
    fun `nobody deletes their account before it said who goes on charging, and it is asked again as they come back`() {
        val answer = CompletableDeferred<ServiceAnswer>()

        played(plan = { answer.await() }) { app, _ ->
            openPage()
            waitFor(hasText("Loading…"))
            waitFor(hasText("Delete account") and hasClickAction() and isNotEnabled())
            answer.complete(plan("app_store", renews = true))
            waitFor(hasText("Apple keeps charging until you cancel. Cancel it on your iPhone."))
            waitFor(hasText("Delete account") and hasClickAction() and isEnabled())

            app.activity.pause().stop()
            app.server.plan = { plan("app_store", renews = false) }
            app.activity.restart().resume()
            waitFor(hasText("Windmill One won’t renew, so Apple won’t charge again."))

            // Where the account does not say, nobody is held up, and what it said before is no more taken for true.
            app.activity.pause().stop()
            app.server.plan = { null }
            app.activity.restart().resume()
            waitFor(hasText("Couldn’t load your plan. Any subscription keeps charging until you cancel."))
            waitFor(hasText("Delete account") and hasClickAction() and isEnabled())
            val failed = app.told.filterIsInstance<AppEvent.ApiRequestFailed>().map { it.operation to it.failure }
            assertEquals(listOf(ApiOperation.READ_SUBSCRIPTION to ApiFailure.TRANSPORT), failed)
        }
    }

    @Test
    fun `whoever types another address or finds the page again is asked once more`() = played { app, pages ->
        openPage()
        deletesAccount()
        waitFor(hasText("Couldn’t delete your account. Check your connection and try again."))
        onNode(hasSetTextAction()).performTextReplacement("jane@example.com")
        waitFor(hasText("Delete account") and hasClickAction() and isNotEnabled())
        onNode(hasSetTextAction()).performTextReplacement("john@example.com")
        waitForIdle()
        assertEquals(0, count(hasText("Try again")))
        deletesAccount()
        waitFor(hasText("Try again"))
        assertEquals(List(2) { Method.DELETE }, app.server.asked)

        // The services do not say either whether the account goes on.
        runOnIdle { pages.back() }
        waitUntilSo { app.server.asked.size == 3 }
        tap("Delete account")
        waitFor(hasText("Delete account") and hasClickAction() and isNotEnabled())
        assertEquals(0, count(hasText("Try again")))
        assertEquals(List(2) { Method.DELETE } + Method.GET, app.server.asked)

        startsAnew(app, Page.DeleteAccount) { next, _ ->
            waitFor(hasText("Delete account") and hasClickAction() and isNotEnabled())
            onNode(hasSetTextAction()).performTextReplacement("john@example.com")
            next.server.closes = { CLOSED }
            deletesAccount()
            waitFor(hasText("Your account is deleted"))
            assertEquals(listOf(Method.GET, Method.DELETE), next.server.asked)
        }
    }

    // The process that asked for the deletion has died, so in the next one nobody waits for its answer.
    @Test
    fun `whoever finds the page again while the phone looks into the deletion sees that, and then reads their plan and may delete`() = played { app, _ ->
        app.server.closes = { awaitCancellation() }
        openPage()
        deletesAccount()
        waitFor(hasText("Deleting…"))

        val shown = CompletableDeferred<ServiceAnswer?>()
        startsAnew(app, Page.DeleteAccount, shown = shown) { next, _ ->
            next.server.plan = { plan("app_store", renews = true) }
            waitFor(SemanticsMatcher.keyIsDefined(SemanticsProperties.ProgressBarRangeInfo))
            assertEquals(0, count(hasText("Loading…")))

            shown.complete(null)
            waitFor(hasText("Apple keeps charging until you cancel. Cancel it on your iPhone."))
            next.server.closes = { CLOSED }
            onNode(hasSetTextAction()).performTextReplacement("john@example.com")
            deletesAccount()
            waitFor(hasText("Your account is deleted"))
            assertEquals(listOf(Method.GET, Method.DELETE), next.server.asked)
        }
    }

    // Android copies the stores and no credential, and the phone they came from had asked for the deletion.
    @Test
    fun `a phone set up from one that was deleting the account asks once without a session, and says what it hears`() {
        val gone = "Sign in before Feb 14 to bring it back."
        val unclear = "It’s not clear whether your account was deleted. Sign in again to check. If it was, that brings it back."

        for ((closed, said) in listOf(CLOSED to gone, ServiceAnswer(401, ByteArray(0)) to unclear)) {
            played { app, _ ->
                openPage()
                deletesAccount()
                waitFor(hasText("Couldn’t delete your account. Check your connection and try again."))

                File(folder.root, "left_out").deleteRecursively()
                File(folder.root, "sessions").delete()
                startsAnew(app, Page.DeleteAccount, closed = closed) { next, _ ->
                    waitFor(hasText(said))
                    next.account.goOnAsBefore()
                    waitUntilSo { next.account.progress != null }
                    assertEquals(listOf(Method.DELETE to null), next.server.asked zip next.server.sessions)
                    assertEquals(if (closed == CLOSED) null else "john@example.com", next.account.person?.email)
                }
            }
            folder.root.listFiles().orEmpty().forEach { it.deleteRecursively() }
        }
    }

    @Test
    fun `nobody stands in an account that is deleted, though the phone cannot let go of it yet`() = played { app, pages ->
        fun stands() = waitFor(hasText("Its data is still on this phone."))

        openPage()
        app.server.closes = {
            app.seal.isInReach = false
            CLOSED
        }
        deletesAccount()
        stands()
        waitFor(hasText("Sign in before Feb 14 to bring it back."))
        assertEquals(listOf<Page>(Page.AccountDeleted), pages.all.toList())
        assertEquals(0, count(hasText("Done")))

        // Neither a tile nor the next start leads into a room of it.
        app.way = Way.WriteTonight
        waitForIdle()
        assertEquals(listOf<Page>(Page.AccountDeleted), pages.all.toList())
        startsAnew(app, Page.Account, isKeyInReach = false) { next, nextPages ->
            stands()
            assertEquals(listOf<Page>(Page.AccountDeleted), nextPages.all.toList())

            next.seal.isInReach = true
            tap("Try again")
            waitFor(hasText("Done"))
            assertEquals(0, count(hasText("Its data is still on this phone.")))
            assertEquals(Whose.Phones, next.account.whose)
            assertEquals(emptyList<Method>(), next.server.asked)
        }
        assertEquals(listOf(Method.DELETE), app.server.asked)
    }

    private fun plan(shop: String, renews: Boolean): ServiceAnswer {
        val days = """"currentPeriod":{"start":1000,"end":2000},"accessUntil":null,"nextChargeAt":null,"nextCharge":null,"endedAt":null,"endReason":null"""
        val held = """{"store":"$shop","state":"active","autoRenew":$renews,$days}"""

        return ServiceAnswer(200, """{"windmillOne":true,"environment":"production","governing":$held,"others":[]}""".toByteArray())
    }

    private companion object {
        val TODAY: LocalDate = LocalDate.parse("2026-01-01")
        val CLOSED = ServiceAnswer(200, """{"closesMs":1802592000000,"closingOn":"2027-02-14T08:00:00Z"}""".toByteArray())
        val NO_PLAN = ServiceAnswer(200, """{"windmillOne":false,"environment":"production","governing":null,"others":[]}""".toByteArray())
        val OPEN = """{"signInMethods":[{"kind":"email","email":"john@example.com"}]}""".toByteArray()
    }
}
