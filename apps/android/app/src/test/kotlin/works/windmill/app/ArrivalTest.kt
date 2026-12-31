package works.windmill.app

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.Text
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import java.io.File
import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import works.windmill.app.account.AccountDoors
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.OpenedSession
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.Whose
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.app.syncing.Sessions
import works.windmill.core.AccountProgress
import works.windmill.core.AppEvent
import works.windmill.core.Heard
import works.windmill.core.JoinChoice
import works.windmill.core.LeaveAnswer
import works.windmill.core.RestoreStage
import works.windmill.pictures.waitUntilSo
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.shell.Room
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.SessionVault

// A new phone, signed in to by somebody who has another, over the services' own rules.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class ArrivalTest {
    @get:Rule
    val folder = TemporaryFolder()

    // The account's own service takes any code. One product may keep its records back.
    private class Server(private val plain: Network) : Network by plain {
        var slow: String? = null
        val isThere = CompletableDeferred<Unit>()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (request.path == "/v1/auth/verify-code") {
                val opened = """{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"session of John Doe"}"""
                return ServiceAnswer(200, opened.toByteArray())
            }
            if (request.path == "/v1/auth/logout") return ServiceAnswer(204, ByteArray(0))
            if (request.path == "/$slow/v1/sync/pull") isThere.await()

            return plain.send(request)
        }
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    // No look is answered before `answers` says so.
    private inner class App(origin: String, root: File, answers: Deferred<Unit>, val scope: CoroutineScope) {
        val server = Server(PlainNetwork(origin, lostAnswers = 0))
        val told = mutableListOf<AppEvent>()
        private val phone = phoneDevice(root)
        private val vault = SessionVault({ File(root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), told::add, { }, scope)
        private val update = UpdateKeeper(phone, NoTraining(), told::add, scope)

        // Where the sign-in stood at each look.
        val lookedAt = mutableListOf<AccountProgress?>()
        private val stored = StoredArrival(phone)
        private val arrivals = Arrivals {
            lookedAt += account.progress
            stored.look().also { answers.await() }
        }
        val signIn = SignInKeeper(AccountDoors(server, told::add), account, update, ArrivalKeeper(arrivals, told::add, scope), told::add, scope)
        val driver = Driver(phone, server, vault::holding, { }, scope)

        suspend fun writes(words: String) = checkNotNull(StoredJournal(phone).read()).save(LocalDate.parse("2026-01-02"), words, over = "")

        val restored get() = told.filterIsInstance<AppEvent.SignInRestore>().map { it.stage }
    }

    // One thing that the other phone made of a product.
    private class Made(val product: String, val make: suspend CoroutineScope.(PhoneDevice) -> Unit)

    private val journalPage =
        Made("journal") { phone -> checkNotNull(StoredJournal(phone).read()).save(LocalDate.parse("2026-01-01"), "Big task", over = "") }

    // It returns once the service has it. The services say what was written last by when they took it, so whatever comes next is the later one there too.
    private suspend fun CoroutineScope.brings(services: ServicesOnLoopback, other: File, made: Made) {
        val phone = phoneDevice(other)
        made.make(this, phone)

        val sessions = Sessions { account -> Holding.Kept(Credential("session of $account")) }
        val driver = Driver(phone, PlainNetwork(services.origin, lostAnswers = 0), sessions, { }, this)
        driver.start()
        driver.hear(Heard.InFront)
        withTimeout(30_000) {
            while (withContext(Dispatchers.IO) { services.records(made.product) }.none { it.startsWith("acct:John Doe") }) delay(100)
        }
    }

    private fun played(
        made: List<Made>,
        first: Page = Page.WhereToStart,
        answers: Deferred<Unit> = CompletableDeferred(Unit),
        uses: ComposeUiTest.(App, Pages) -> Unit,
    ) = runEmptyComposeUiTest {
        val (other, new) = listOf("other", "new").map(folder::newFolder)
        ServicesOnLoopback(listOf(other)).use { services ->
            for (each in made) {
                runBlocking {
                    brings(services, other, each)
                    coroutineContext.job.cancelChildren()
                }
            }

            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
            val app = App(services.origin, new, answers, scope)
            val pages = Pages(first)
            scope.launch { app.account.resume() }
            app.driver.start()
            app.driver.hear(Heard.InFront)
            val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
            activity.get().setContent {
                Windmill(pages, remembersNothing(), { Text("The journal") }, { Text("The gym") }, { Text("The roadmaps") }, signIn = app.signIn)
            }
            waitUntilSo { app.account.progress != null }

            uses(app, pages)
            scope.cancel()
            activity.close()
        }
    }

    private fun ComposeUiTest.signIn(pages: Pages) {
        pages.open(Page.EmailCode("john@example.com"))
        waitForIdle()
        onNode(hasSetTextAction()).performTextReplacement("123456")
        waitForIdle()
    }

    // For what must not happen: longer than the app takes between two looks.
    private fun ComposeUiTest.waitALittle() {
        val end = System.nanoTime() + 1_000_000_000
        waitUntilSo { System.nanoTime() > end }
    }

    private fun ComposeUiTest.stands(words: String) = onAllNodes(hasText(words, substring = true)).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun `what comes back is counted on its page, which leads to the room written to last once that is here`() = played(
        made = listOf(
            journalPage,
            Made("gym") { phone ->
                checkNotNull(StoredGym(phone).read()).workout.start(routine = null)
                val open = checkNotNull(StoredGym(phone).read()).workout
                assertEquals(GymEnd.Done, open.finish(checkNotNull(open.open).id))
            },
        ),
    ) { app, pages ->
        app.server.slow = "gym"
        signIn(pages)
        waitUntilSo { stands("1 of 1 page") }
        assertEquals(listOf<Page>(Page.BringingBack), pages.all.toList())
        val shown = listOf("SIGNED IN WITH EMAIL", "Bringing it back", "Opening Gym as soon as it’s ready.", "0 of 1 workout").map { stands(it) }
        assertEquals(List(4) { true }, shown)
        assertEquals(listOf(RestoreStage.STARTED), app.restored)

        app.server.isThere.complete(Unit)
        waitUntilSo { pages.all.toList() == listOf<Page>(Page.InRoom(Room.Gym)) }
        waitUntilSo { stands("The gym") }
        waitUntilSo { app.restored.size == 3 }
        assertEquals(listOf(RestoreStage.STARTED, RestoreStage.ROOM_OPENED, RestoreStage.COMPLETE), app.restored)
        assertEquals(listOf(null, null), listOf(app.signIn.arrivals.opening, app.signIn.arrivals.arrival))
    }

    // The first look is asked for as the app starts, and finds nobody signed in.
    @Test
    fun `whoever signs in before the first look is answered is led to what comes back`() {
        val answers = CompletableDeferred<Unit>()
        played(
            made = listOf(journalPage),
            answers = answers,
        ) { app, pages ->
            waitUntilSo { app.lookedAt.size == 1 }
            signIn(pages)
            waitUntilSo { app.account.whose is Whose.Persons && pages.all.toList() == listOf<Page>(Page.WhereToStart) }
            waitALittle()
            assertEquals(1, app.lookedAt.size)

            answers.complete(Unit)
            waitUntilSo { pages.all.toList() == listOf<Page>(Page.InRoom(Room.Journal)) }
            assertEquals(listOf(RestoreStage.STARTED, RestoreStage.ROOM_OPENED, RestoreStage.COMPLETE), app.restored)
        }
    }

    // Google signs in over the page to start on, which stays as it is, and its person may be away from the app until that is done.
    @Test
    fun `whoever is signed in while no screen is drawn is led to what comes back`() = played(made = listOf(journalPage)) { app, pages ->
        waitUntilSo { app.lookedAt.size == 1 }

        mainClock.autoAdvance = false
        val john = OpenedSession("John Doe", Credential("session of John Doe"), name = "John", email = "john@example.com")
        val signedIn = app.scope.async { app.account.signIn(john) }
        waitUntilSo { signedIn.isCompleted }
        assertEquals(AccountProgress.Rests to listOf<Page>(Page.WhereToStart), app.account.progress to pages.all.toList())

        mainClock.autoAdvance = true
        waitUntilSo { pages.all.toList() == listOf<Page>(Page.InRoom(Room.Journal)) }
    }

    @Test
    fun `whoever has roadmaps alone comes into Roadmap while they are still coming, and nothing is counted`() = played(
        made = listOf(
            Made("roadmap") { phone ->
                val keeper = RoadmapKeeper(StoredRoadmap(phone), NobodyShares, this)
                keeper.look()
                coroutineContext.job.children.forEach { it.join() }
                keeper.create(NewRoadmap(checkNotNull(keeper.newRoadmapId()), "Big roadmap", plan = null))
            },
        ),
    ) { app, pages ->
        app.server.slow = "roadmap"
        signIn(pages)
        waitUntilSo { stands("The roadmaps") }
        assertEquals(listOf<Page>(Page.InRoom(Room.Roadmap)), pages.all.toList())
        assertEquals(emptyList<RestoreStage>(), app.restored)
    }

    @Test
    fun `whoever went into a room while they were asked something stays there`() = played(
        made = listOf(journalPage),
    ) { app, pages ->
        val written = app.scope.async { app.writes("Small task") }
        waitUntilSo { written.isCompleted }
        signIn(pages)
        waitUntilSo { app.account.progress is AccountProgress.Asks }
        waitALittle()
        assertEquals(emptyList<AccountProgress?>(), app.lookedAt.filter { it != AccountProgress.Rests })

        pages.replaceAll(Page.InRoom(Room.Roadmap))
        app.account.answer(JoinChoice.ADD)
        waitUntilSo { app.account.progress == AccountProgress.Rests }
        waitALittle()
        assertEquals(listOf<Page>(Page.InRoom(Room.Roadmap)), pages.all.toList())
        assertEquals(emptyList<RestoreStage>(), app.restored)
    }

    @Test
    fun `whoever taps a room before the first look is answered stays there, and nobody looks while the app is behind`() = played(
        made = listOf(journalPage),
    ) { app, pages ->
        app.server.slow = "journal"
        app.signIn.arrivals.hearFront(isInFront = false)
        signIn(pages)
        waitUntilSo { app.account.progress == AccountProgress.Rests && pages.standAt(Page.WhereToStart) }
        waitALittle()
        assertEquals(emptyList<RestoreStage>(), app.restored)

        pages.replaceAll(Page.InRoom(Room.Roadmap))
        waitForIdle()
        app.signIn.arrivals.hearFront(isInFront = true)
        waitUntilSo { app.restored == listOf(RestoreStage.STARTED) }
        waitALittle()
        assertEquals(listOf<Page>(Page.InRoom(Room.Roadmap)), pages.all.toList())

        app.server.isThere.complete(Unit)
        waitUntilSo { app.restored == listOf(RestoreStage.STARTED, RestoreStage.COMPLETE) }
        assertEquals(listOf<Page>(Page.InRoom(Room.Roadmap)), pages.all.toList())
    }

    @Test
    fun `whoever leaves and comes back at once is led into their room again`() = played(
        made = listOf(journalPage),
    ) { app, pages ->
        signIn(pages)
        waitUntilSo { pages.standAt(Page.InRoom(Room.Journal)) }

        val leaving = app.scope.async { app.account.askToLeave("John Doe") }
        waitUntilSo { app.account.progress is AccountProgress.AsksToLeave || leaving.isCompleted }
        if (!leaving.isCompleted) app.account.answer(LeaveAnswer.DISCARD)
        waitUntilSo { leaving.isCompleted && pages.standAt(Page.WhereToStart) }

        signIn(pages)
        waitUntilSo { pages.standAt(Page.InRoom(Room.Journal)) }
    }

    @Test
    fun `a page that Android kept without its app leads back to Where to start`() =
        played(made = emptyList(), first = Page.BringingBack) { _, pages ->
            waitUntilSo { pages.all.toList() == listOf<Page>(Page.WhereToStart) }
        }

    @Test
    fun `whoever has nothing in their account chooses a room, as before`() = played(made = emptyList()) { app, pages ->
        signIn(pages)
        waitUntilSo { app.account.progress == AccountProgress.Rests && pages.all.toList() == listOf<Page>(Page.WhereToStart) }
        waitALittle()
        assertEquals(listOf<Page>(Page.WhereToStart), pages.all.toList())
        assertEquals(emptyList<RestoreStage>(), app.restored)
    }
}
