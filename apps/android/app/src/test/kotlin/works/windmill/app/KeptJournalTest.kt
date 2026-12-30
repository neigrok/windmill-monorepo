package works.windmill.app

import android.view.View
import android.view.ViewGroup
import android.widget.EditText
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
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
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
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.journal.LookingBack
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
        val told = CompletableDeferred<String>()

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

    private val john = OpenedSession("John Doe", Credential("one"), name = "John", email = "john@example.com")

    private inner class App(val scope: CoroutineScope) {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        val service = Service()
        private val phone = phoneDevice(folder.root)
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val ai = AiAnswersKeeper(phone, phone.Lane(), service, vault, { }, scope)
        val journal = JournalKeeper(StoredJournal(phone), scope, onWords = { }) { 100 }
        val lookingBack = LookingBack(NoEchoes, scope)
        val account = AccountKeeper(phone, service, vault, { }, { }, BrokenStores(phone, { }, scope), { }, ai::readAgain, scope)

        var isOpen by mutableStateOf(true)
        var asksToWrite by mutableStateOf(true)

        // None until the journal is open.
        val field get() = edit(activity.get().window.decorView)

        private fun edit(view: View): EditText? = when (view) {
            is EditText -> view
            is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { edit(view.getChildAt(it)) }
            else -> null
        }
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
}
