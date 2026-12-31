package works.windmill.app

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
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
import works.windmill.app.account.Person
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.Whose
import works.windmill.core.AccountProgress
import works.windmill.pictures.waitUntilSo
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.SessionVault

// The people whom an account has blocked, as it finds them in You and lets them go, over the app's own files.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class BlockedPeopleTest {
    @get:Rule
    val folder = TemporaryFolder()

    // What the service says of blocks, as it was agreed. To anything else nobody answers.
    private class Server : Network {
        var blocks: suspend (query: String) -> ServiceAnswer? = { null }
        var unblocks: ServiceAnswer? = ServiceAnswer(204, ByteArray(0))
        val asked = mutableListOf<String>()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? = when {
            request.path.startsWith("/v1/blocks") -> {
                asked += "${request.method} ${request.path}"
                blocks(request.path.substringAfter("?"))
            }
            request.path.endsWith("/block") -> {
                asked += "${request.method} ${request.path}"
                unblocks
            }
            else -> null
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private inner class App(scope: CoroutineScope) {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        val server = Server()
        private val phone = phoneDevice(folder.root)
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), { }, { }, scope)
        private val doors = AccountDoors(server) { }
        val signIn = SignInKeeper(doors, account, UpdateKeeper(phone, NoTraining(), { }, scope), ArrivalKeeper(StoredArrival(phone), { }, scope), { }, scope)
        private val shared = SharedRoadmapsKeeper(phone, StoredRoadmap(phone), server, doors, vault, { }) { account.person?.account }
        val blocked = BlockedPeopleKeeper(server, vault, shared, { }, scope)
        val remembered = remembersNothing()
    }

    // John Doe is signed in and stands in You.
    private fun played(blocks: suspend (query: String) -> ServiceAnswer?, uses: ComposeUiTest.(App, Pages, CoroutineScope) -> Unit) =
        runEmptyComposeUiTest {
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
            val app = App(scope)
            app.server.blocks = blocks
            scope.launch {
                app.account.resume()
                app.account.signIn(OpenedSession("John Doe", Credential("session of John Doe"), name = "John", email = "john@example.com"))
            }
            waitUntilSo { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }

            val pages = Pages(Page.You)
            app.activity.get().setContent { Windmill(pages, app.remembered, {}, {}, {}, signIn = app.signIn, blocked = app.blocked) }
            waitFor("John")
            uses(app, pages, scope)
            scope.cancel()
            app.activity.close()
        }

    private fun ComposeUiTest.count(words: String) = onAllNodes(hasText(words)).fetchSemanticsNodes().size

    private fun ComposeUiTest.waitFor(words: String, times: Int = 1) {
        waitUntilSo { count(words) == times }
        waitForIdle()
    }

    private fun ComposeUiTest.tapFirst(words: String) {
        onAllNodes(hasText(words) and hasClickAction()).onFirst().performClick()
        waitForIdle()
    }

    private fun ComposeUiTest.comeBack(app: App) {
        val asked = app.server.asked.size
        app.activity.pause().stop()
        app.activity.restart().resume()
        waitUntilSo { app.server.asked.size > asked }
        waitForIdle()
    }

    private fun said(body: String) = ServiceAnswer(200, body.toByteArray())

    private fun row(number: Int) = """{"treeId": "t_${"%016x".format(number)}", "blockedAt": 1893456000000, "title": "Roadmap $number"}"""

    private fun listed(rows: List<String>, count: Int) = said("""{"blocks": [${rows.joinToString()}], "count": $count}""")

    @Test
    fun `whoever is blocked is found in You by their roadmap, and the row there goes with the last of them`() {
        val public = """{"treeId": "t_0000000000000001", "blockedAt": 1893456000000, "title": "Big roadmap"}"""
        val closed = """{"treeId": "t_0000000000000002", "blockedAt": 1893369600000}"""

        played({ listed(listOf(public, closed), count = 2) }) { app, pages, _ ->
            waitFor("Blocked people")
            waitFor("2")
            tapFirst("Blocked people")
            waitFor("Big roadmap")
            waitFor("A roadmap that isn’t public now")

            tapFirst("Unblock")
            waitFor("Big roadmap", times = 0)
            app.server.unblocks = null
            tapFirst("Unblock")
            waitFor("This needs a connection.")
            waitFor("A roadmap that isn’t public now")

            app.server.unblocks = ServiceAnswer(404, ByteArray(0))
            tapFirst("Unblock")
            waitFor("A roadmap that isn’t public now")
            app.server.unblocks = ServiceAnswer(204, ByteArray(0))
            tapFirst("Unblock")
            waitFor("Nobody is blocked")

            app.server.blocks = { null }
            runOnIdle { pages.back() }
            waitFor("John")
            assertEquals(0, count("Blocked people"))
            val calls = app.server.asked.filter { it.startsWith("DELETE") }
            val last = "DELETE /v1/trees/t_0000000000000002/block"
            assertEquals(listOf("DELETE /v1/trees/t_0000000000000001/block", last, last, last), calls)
        }
    }

    @Test
    fun `You says what was heard last and no fault, and the page of them says that it could not load`() = played({ null }) { app, pages, _ ->
        assertEquals(0, count("Blocked people"))

        // A service that has no such door yet.
        app.server.blocks = { ServiceAnswer(404, ByteArray(0)) }
        comeBack(app)
        assertEquals(0, count("Blocked people"))
        runOnIdle { pages.open(Page.BlockedPeople) }
        waitFor("Couldn’t load")
        app.server.blocks = { listed(listOf(row(1)), count = 1) }
        tapFirst("Try again")
        waitFor("Roadmap 1")

        app.server.blocks = { null }
        runOnIdle { pages.back() }
        waitFor("Blocked people")
        comeBack(app)
        waitFor("Blocked people")
        waitFor("1")
    }

    // Jane Doe was blocked on another device after the first ones came, and has moved the others on by one.
    @Test
    fun `the next of them come as the last ones come near, and nobody stands there twice`() {
        val after = listOf(50) + (51..60)
        val blocks: suspend (String) -> ServiceAnswer? = { query ->
            if (query == "offset=0&limit=50") listed((1..50).map(::row), count = 60) else listed(after.map(::row), count = 61)
        }

        played(blocks) { app, pages, _ ->
            runOnIdle { pages.open(Page.BlockedPeople) }
            waitFor("Roadmap 1")
            assertEquals(setOf("GET /v1/blocks?offset=0&limit=50"), app.server.asked.toSet())

            onNode(hasScrollToIndexAction()).performScrollToIndex(45)
            waitUntilSo { app.blocked.known(checkNotNull(app.account.person))?.roadmaps?.size == 60 }
            onNode(hasScrollToIndexAction()).performScrollToIndex(60)
            waitFor("Roadmap 60")
            assertEquals(1, app.server.asked.count { it == "GET /v1/blocks?offset=50&limit=50" })
        }
    }

    @Test
    fun `the next of them that did not come are asked for once more as somebody comes back`() {
        var isThere = false
        val next = "offset=50&limit=50"
        val blocks: suspend (String) -> ServiceAnswer? = { query ->
            if (query == next) listed((51..60).map(::row), count = 60).takeIf { isThere } else listed((1..50).map(::row), count = 60)
        }

        played(blocks) { app, pages, _ ->
            runOnIdle { pages.open(Page.BlockedPeople) }
            waitFor("Roadmap 1")
            onNode(hasScrollToIndexAction()).performScrollToIndex(50)
            waitUntilSo { "GET /v1/blocks?$next" in app.server.asked }
            waitForIdle()
            assertEquals(0, count("Roadmap 51"))

            isThere = true
            comeBack(app)
            waitUntilSo { app.blocked.known(checkNotNull(app.account.person))?.roadmaps?.size == 60 }
        }
    }

    @Test
    fun `an answer that comes after its account has left is shown to nobody`() = played({ null }) { app, _, scope ->
        val john = checkNotNull(app.account.person)
        val jane = Person("Jane Doe", name = "Jane", email = "jane@example.com", isPaused = false)
        val answer = CompletableDeferred<ServiceAnswer>()
        app.server.blocks = { answer.await() }
        val asked = app.server.asked.size
        val reading = scope.launch { app.blocked.read(john) }
        waitUntilSo { app.server.asked.size > asked }

        app.blocked.forget()
        answer.complete(listed(listOf(row(1)), count = 1))
        waitUntilSo { reading.isCompleted }
        assertEquals(null to null, app.blocked.known(john) to app.blocked.known(jane))

        scope.launch { app.blocked.read(john) }
        waitUntilSo { app.blocked.known(john)?.count == 1uL }
        assertEquals(null, app.blocked.known(jane))
    }
}
