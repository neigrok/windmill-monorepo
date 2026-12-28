package works.windmill.app.account

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import java.io.File
import java.time.LocalDate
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
import works.windmill.app.BrokenStores
import works.windmill.app.JournalKeeper
import works.windmill.app.Page
import works.windmill.app.Pages
import works.windmill.app.StoredJournal
import works.windmill.app.Windmill
import works.windmill.app.phoneDevice
import works.windmill.app.remembersNothing
import works.windmill.core.AccountAction
import works.windmill.core.AccountScreen
import works.windmill.core.AccountProgress
import works.windmill.core.AppEvent
import works.windmill.gym.GymRoom
import works.windmill.journal.JournalRoom
import works.windmill.roadmap.RoadmapRoom
import works.windmill.shell.Room
import works.windmill.shell.SignInOffer
import works.windmill.shell.SignInRefusal
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.SessionVault

// The way in as a person goes it, over the app's own stores.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class SignInTest {
    @get:Rule
    val folder = TemporaryFolder()

    // Knows one code. The products' services do not answer.
    private class Server : Network {
        val asked = mutableListOf<String>()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            val body = request.body.orEmpty()
            asked += request.path

            return when {
                request.path == "/v1/auth/magic-link" -> ServiceAnswer(200, ByteArray(0))
                request.path == "/v1/auth/logout" -> ServiceAnswer(204, ByteArray(0))
                request.path != "/v1/auth/verify-code" -> null
                "\"code\":\"222222\"" in body -> ServiceAnswer(200, OPENED.replace("John Doe", "Jane Doe").toByteArray())
                "\"code\":\"123456\"" in body -> ServiceAnswer(200, OPENED.toByteArray())
                else -> ServiceAnswer(410, ByteArray(0))
            }
        }
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private inner class App(scope: CoroutineScope) {
        val server = Server()
        val told = mutableListOf<AppEvent>()
        val phone = phoneDevice(folder.root)
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), told::add, scope)
        val signIn = SignInKeeper(AccountDoors(server, told::add), account, told::add, scope)
        val journal = JournalKeeper(StoredJournal(phone), scope) { 100 }

        fun words(): String = runBlocking { checkNotNull(StoredJournal(phone).read()).words(DAY) }

        fun writes(words: String) = runBlocking { checkNotNull(StoredJournal(phone).read()).save(DAY, words, over = words()) }
    }

    private fun played(first: Page, uses: ComposeUiTest.(App, Pages) -> Unit) = runEmptyComposeUiTest {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        val app = App(scope)
        val pages = Pages(first)
        scope.launch { app.account.resume() }
        activity.get().setContent {
            Windmill(pages, remembersNothing(), { JournalRoom(it) }, { GymRoom(it) }, { RoadmapRoom(it) }, signIn = app.signIn)
        }
        waitUntil(timeoutMillis = 30_000) { app.account.progress != null }

        uses(app, pages)
        scope.cancel()
        activity.close()
    }

    private fun ComposeUiTest.tap(words: String) {
        val button = hasText(words) and hasClickAction()
        waitUntil(timeoutMillis = 30_000) { onAllNodes(button).fetchSemanticsNodes().isNotEmpty() }
        onNode(button).performClick()
        waitForIdle()
    }

    private fun ComposeUiTest.typeAddress() {
        onNode(hasSetTextAction()).performTextInput("john@example.com")
        tap("Send code")
    }

    @Test
    fun `an address, a wrong code and the right one lead back to where the person came from, signed in`() =
        played(Page.WhereToStart) { app, pages ->
            tap("Sign in")
            tap("Continue with email")
            typeAddress()
            waitUntil(timeoutMillis = 30_000) { pages.all.last() == Page.EmailCode("john@example.com") }
            waitForIdle()

            onNode(hasSetTextAction()).performTextReplacement("654321")
            waitUntil(timeoutMillis = 30_000) { app.signIn.refusal != null }
            assertEquals(listOf(Page.WhereToStart, Page.EmailAddress, Page.EmailCode("john@example.com")), pages.all.toList())

            onNode(hasSetTextAction()).performTextReplacement("123456")
            waitUntil(timeoutMillis = 30_000) { pages.all.toList() == listOf<Page>(Page.WhereToStart) }
            assertEquals(Whose.Persons(Person("John Doe", "John", "john@example.com", isPaused = false)), app.account.whose)
            assertEquals(0, onAllNodes(hasText("Sign in")).fetchSemanticsNodes().size)

            val screens = app.told.filterIsInstance<AppEvent.FirstRunScreenViewed>().map { it.screen }
            assertEquals(listOf(AccountScreen.KEEP, AccountScreen.ADDRESS, AccountScreen.CODE), screens)
        }

    @Test
    fun `a sign-in that no service answers for waits in You, and is taken back there with nothing lost`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            app.writes("Big task")
            pages.open(Page.You)
            tap("Continue with email")
            typeAddress()
            waitUntil(timeoutMillis = 30_000) { pages.all.last() is Page.EmailCode }
            waitForIdle()
            onNode(hasSetTextAction()).performTextReplacement("123456")

            tap("Try again")
            assertEquals(listOf(Page.InRoom(Room.Journal), Page.You), pages.all.toList())
            tap("Cancel sign-in")
            waitUntil(timeoutMillis = 30_000) { onAllNodes(hasText("Continue with email")).fetchSemanticsNodes().isNotEmpty() }
            assertEquals(Whose.Phones, app.account.whose)
            assertEquals("Big task", app.words())
            waitUntil(timeoutMillis = 30_000) { "/v1/auth/logout" in app.server.asked }

            val choices = app.told.filterIsInstance<AppEvent.FirstRunChoice>().map { it.screen to it.action }
            val expected = listOf(
                AccountScreen.YOU to AccountAction.EMAIL,
                AccountScreen.AUTH_PENDING to AccountAction.RETRY,
                AccountScreen.AUTH_PENDING to AccountAction.CANCEL,
            )
            assertEquals(expected, choices)
        }

    @Test
    fun `whoever goes on from the pages' offer is made it again, and whoever closes it is not`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            app.writes("Big task")
            app.journal.look()
            waitUntil(timeoutMillis = 30_000) { app.journal.offersKeep }

            app.signIn.offer(SignInOffer.KeepPages, onDeclined = app.journal::declineKeep)
            tap("Continue with email")
            runOnIdle { pages.back() }
            app.journal.look()
            waitForIdle()
            assertEquals(true, app.journal.offersKeep)

            app.signIn.offer(SignInOffer.KeepPages, onDeclined = app.journal::declineKeep)
            waitForIdle()
            onNode(SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)).performSemanticsAction(SemanticsActions.Dismiss)
            waitUntil(timeoutMillis = 30_000) { !app.journal.offersKeep }
            assertEquals(false, app.signIn.isOffering)
        }

    private fun ComposeUiTest.signIn(app: App) {
        app.signIn.check("john@example.com", "123456")
        waitUntil(timeoutMillis = 30_000) { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }
        waitForIdle()
    }

    @Test
    fun `whoever stays at the question is signed in as before, and whoever leaves finds the way in`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            signIn(app)
            runOnIdle { pages.open(Page.You) }
            tap("John")
            assertEquals(Page.Account, pages.all.last())

            tap("Sign out")
            tap("Cancel")
            waitUntil(timeoutMillis = 30_000) { app.account.progress == AccountProgress.Rests }
            assertEquals(listOf(Page.InRoom(Room.Journal), Page.You, Page.Account), pages.all.toList())
            assertEquals(true, app.account.whose is Whose.Persons)

            tap("Sign out")
            val confirmed = hasText("Sign out") and hasClickAction() and hasAnyAncestor(isDialog())
            waitUntil(timeoutMillis = 30_000) { onAllNodes(confirmed).fetchSemanticsNodes().isNotEmpty() }
            onNode(confirmed).performClick()
            waitUntil(timeoutMillis = 30_000) { pages.all.toList() == listOf<Page>(Page.WhereToStart) }
            assertEquals(Whose.Phones, app.account.whose)

            val choices = app.told.filterIsInstance<AppEvent.FirstRunChoice>().map { it.action }
            val expected = listOf(AccountAction.SIGN_OUT, AccountAction.CANCEL, AccountAction.SIGN_OUT, AccountAction.KEEP)
            assertEquals(expected, choices)
        }

    @Test
    fun `what the account has not confirmed is counted, and is there again after it was kept`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            signIn(app)
            app.writes("Big task")
            runOnIdle { pages.open(Page.You) }
            waitUntil(timeoutMillis = 30_000) { onAllNodes(hasText("Not backed up yet")).fetchSemanticsNodes().isNotEmpty() }

            tap("John")
            tap("Sign out")
            val asked = hasText("1 change hasn’t been confirmed", substring = true)
            waitUntil(timeoutMillis = 30_000) { onAllNodes(asked).fetchSemanticsNodes().isNotEmpty() }
            tap("Keep")
            waitUntil(timeoutMillis = 30_000) { pages.all.toList() == listOf<Page>(Page.WhereToStart) }
            assertEquals("", app.words())

            signIn(app)
            assertEquals("Big task", app.words())
        }

    @Test
    fun `another account does not come in beside the one that is here`() = played(Page.You) { app, _ ->
        signIn(app)

        app.signIn.check("jane@example.com", "222222")
        waitUntil(timeoutMillis = 30_000) { app.signIn.refusal != null }
        waitUntil(timeoutMillis = 30_000) { app.account.progress == AccountProgress.Rests }

        assertEquals(SignInRefusal.AnotherAccount, app.signIn.refusal)
        assertEquals(Whose.Persons(Person("John Doe", "John", "john@example.com", isPaused = false)), app.account.whose)
        waitUntil(timeoutMillis = 30_000) { "/v1/auth/logout" in app.server.asked }
    }

    @Test
    fun `without a connection the offer rests, and says why`() = played(Page.InRoom(Room.Gym)) { app, _ ->
        app.signIn.hearNetwork(isThere = false)
        app.signIn.offer(SignInOffer.KeepLog)
        waitForIdle()

        val said = listOf("Keep your log", "Sign-in needs a connection.").map { onAllNodes(hasText(it)).fetchSemanticsNodes().size }
        assertEquals(listOf(1, 1), said)
        onNode(hasText("Continue with email")).performClick()
        waitForIdle()
        assertEquals(true, app.signIn.isOffering)
    }

    private companion object {
        val DAY: LocalDate = LocalDate.parse("2026-01-01")
        const val OPENED = """{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"first-token"}"""
    }
}
