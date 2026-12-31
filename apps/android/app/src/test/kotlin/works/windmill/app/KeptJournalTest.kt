package works.windmill.app

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import java.io.File
import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.OpenedSession
import works.windmill.app.account.Whose
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.core.AccountProgress
import works.windmill.core.LeaveAnswer
import works.windmill.journal.LookingBack
import works.windmill.journal.Writing
import works.windmill.pictures.waitUntilSo
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.SessionVault

// The journal over the app's own files, and the question that it opens with.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class KeptJournalTest {
    @get:Rule
    val folder = TemporaryFolder()

    // What the person has said about echoes on another device, once it is `told`.
    private class Service : Network {
        var told = CompletableDeferred<String>()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (request.path != "/v1/me/ai-services") return null

            val unasked = """{"answer":"unasked","answeredAt":null}"""
            return ServiceAnswer(200, """{"coach":$unasked,"talk":$unasked,"echoes":${told.await()}}""".toByteArray())
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    // The journal's store, which a test may shut.
    private class Shutting(private val store: JournalStore) : JournalStore by store {
        var isOpen = true

        override suspend fun read() = if (isOpen) store.read() else null
    }

    private val john = OpenedSession("John Doe", Credential("one"), name = "John", email = "john@example.com")
    private val jane = OpenedSession("Jane Doe", Credential("two"), name = "Jane", email = "jane@example.com")

    private inner class App(val scope: CoroutineScope) {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        val service = Service()
        private val phone = phoneDevice(folder.root)
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val ai = AiAnswersKeeper(phone, phone.Lane(), service, vault, { }, scope)
        val store = Shutting(StoredJournal(phone))
        val journal = JournalKeeper(store, scope, onWords = { }) { 100 }
        val lookingBack = LookingBack(NoEchoes, scope)
        val account = AccountKeeper(phone, service, vault, { }, { }, BrokenStores(phone, { }, scope), { }, ai::readAgain, scope)

        var isOpen by mutableStateOf(true)
        var asksToWrite by mutableStateOf(true)

        val field get() = activity.get().pageField()
    }

    // A person comes to the journal by a way that asks to write.
    private fun played(uses: ComposeUiTest.(App) -> Unit) = runEmptyComposeUiTest {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val app = App(scope)
        app.activity.get().setContent {
            if (app.isOpen) {
                val window = app.activity.get().window
                KeptJournal(app.journal, app.lookingBack, window, { }, app.ai, app.asksToWrite, { app.asksToWrite = false }) { }
            }
        }

        uses(app)
        scope.cancel()
        app.activity.close()
    }

    private fun ComposeUiTest.isAsked() = onAllNodes(hasText("Turn on echoes?")).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun `the journal opens with the question about echoes, is written on once that is answered, and asks no more`() = played { app ->
        app.scope.launch { app.account.resume() }
        waitUntilSo { isAsked() }
        assertEquals(false to true, app.field?.isEnabled to app.asksToWrite)

        onNode(hasText("Leave off") and hasClickAction()).performClick()
        waitUntilSo { !isAsked() }
        waitUntilSo { !app.asksToWrite && app.field?.isFocused == true }

        runOnIdle { app.isOpen = false }
        waitForIdle()
        runOnIdle { app.isOpen = true }
        waitUntilSo { app.field?.isEnabled == true }
        waitForIdle()
        assertFalse(isAsked())
    }

    @Test
    fun `the note on how to begin stands once on a phone, though nobody has written yet`() = played { app ->
        val nextStart = StoredJournal(phoneDevice(folder.root))
        val tonight = { checkNotNull(runBlocking { nextStart.read() }).tonight(LocalDate.of(2026, 10, 4)) }
        // Whoever comes to write lifts the note, which may be before it was written out.
        runOnIdle { app.asksToWrite = false }

        app.scope.launch { app.account.resume() }
        waitUntilSo { isAsked() }
        onNode(hasText("Leave off") and hasClickAction()).performClick()

        waitUntilSo { !tonight().showsNote }
        assertEquals(Writing.FirstOpen.NoteStands, app.journal.open?.writing?.firstOpen)
        assertTrue(tonight().isFirstOpen)
    }

    @Test
    fun `a journal that could not be read again says so under tonight's page, and is read as a person asks for it`() = played { app ->
        val sentence = hasText("Couldn’t read the journal. Your current writing is kept here; try again.")
        app.scope.launch { app.account.resume() }
        waitUntilSo { isAsked() }
        onNode(hasText("Leave off") and hasClickAction()).performClick()
        waitUntilSo { !isAsked() && app.field?.isEnabled == true }

        app.store.isOpen = false
        runOnIdle { app.journal.look() }
        waitUntilSo { onAllNodes(sentence).fetchSemanticsNodes().isNotEmpty() }

        app.store.isOpen = true
        onNode(hasText("Try again") and hasClickAction()).performClick()
        waitUntilSo { onAllNodes(sentence).fetchSemanticsNodes().isEmpty() }
    }

    @Test
    fun `the question waits for the account's answers, and one given on another device is taken for it`() = played { app ->
        app.scope.launch { app.account.signIn(john) }
        waitUntilSo { app.field?.isEnabled == false }
        assertFalse(isAsked())

        app.service.told.complete("""{"answer":"on","answeredAt":1000}""")
        waitUntilSo { app.field?.isEnabled == true }
        waitForIdle()
        assertFalse(isAsked())
        assertTrue(checkNotNull(app.ai.answers).isEchoesOn)
    }

    @Test
    fun `answers that are long on their way are not waited for, and take the question away as they come`() = played { app ->
        app.scope.launch { app.account.signIn(john) }
        waitUntilSo { isAsked() }
        assertEquals(false, app.field?.isEnabled)

        app.service.told.complete("""{"answer":"off","answeredAt":1000}""")
        waitUntilSo { !isAsked() && app.field?.isEnabled == true }
    }
    @Test
    fun `whoever signs in after somebody who left echoes off is asked too, though the page saw nothing of the change`() = played { app ->
        app.service.told.complete("""{"answer":"off","answeredAt":1000}""")
        app.scope.launch { app.account.signIn(john) }
        waitUntilSo { app.field?.isEnabled == true && app.account.progress == AccountProgress.Rests && !app.ai.isReading }

        app.scope.launch { app.account.askToLeave("John Doe") }
        waitUntilSo { app.account.progress is AccountProgress.AsksToLeave }
        runOnIdle { app.account.answer(LeaveAnswer.KEEP) }
        waitUntilSo { app.account.whose == Whose.Phones && app.account.progress == AccountProgress.Rests && !app.ai.isReading }
        waitForIdle()

        app.service.told = CompletableDeferred("""{"answer":"unasked","answeredAt":null}""")
        mainClock.autoAdvance = false
        app.scope.launch { app.account.signIn(jane) }
        waitUntilSo { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests && !app.ai.isReading }
        mainClock.autoAdvance = true
        waitUntilSo { isAsked() }
        assertEquals(false, app.field?.isEnabled)
    }
}
