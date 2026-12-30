package works.windmill.app

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import kotlinx.coroutines.CompletableDeferred
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.app.talk.NobodyListens
import works.windmill.journal.Writing.FirstOpen
import works.windmill.pictures.waitFor
import works.windmill.pictures.waitUntilSo
import works.windmill.shell.Room
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.ServiceStream
import works.windmill.system.StreamedRequest
import works.windmill.system.StreamingNetwork

// Somebody signs in for the first time, so the services hold nothing of theirs, and the end of the pull is all that comes.
@RunWith(RobolectricTestRunner::class)
@Config(application = NewAccountApplication::class)
@OptIn(ExperimentalTestApi::class)
class NewAccountTest {
    private val app = RuntimeEnvironment.getApplication() as NewAccountApplication

    @Before
    fun open() = app.services.start()

    @After
    fun close() = app.services.close()

    private fun ComposeUiTest.signIn() {
        app.signIn.typeCode("john@example.com", "123456")
        waitUntilSo { app.services.isAskedForAll }
    }

    @Test
    fun `the log says that more may come until the empty account is here`() = runEmptyComposeUiTest {
        val history = "Your full training history needs a connection to finish syncing."
        waitUntilSo { app.remembered.firstPage != null }
        app.remembered.entered(Room.Gym)
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        waitFor(hasText("The log") and hasClickAction())
        onNode(hasText("The log") and hasClickAction()).performClick()
        waitFor(hasText("No workouts yet"))

        signIn()
        waitFor(hasText(history))

        app.services.mayAnswer.complete(Unit)
        waitFor(hasText("No workouts yet"))
        onAllNodesWithText(history).assertCountEquals(0)
        phone.close()
    }

    @Test
    fun `the roadmaps are on their way until the empty account is here`() = runEmptyComposeUiTest {
        waitUntilSo { app.remembered.firstPage != null }
        app.remembered.entered(Room.Roadmap)
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        waitFor(hasText("No roadmaps yet"))

        signIn()
        waitFor(hasText("Still syncing"))

        app.services.mayAnswer.complete(Unit)
        waitFor(hasText("No roadmaps yet"))
        onAllNodesWithText("Still syncing").assertCountEquals(0)
        phone.close()
    }

    @Test
    fun `a journal opened before the empty account is here invites to write once it is`() = runEmptyComposeUiTest {
        waitUntilSo { app.remembered.firstPage != null }
        app.remembered.introductionSeen()
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        waitFor(hasText("Journal"))
        signIn()

        onNode(hasText("Journal")).performClick()
        waitUntilSo { app.journal.open != null }
        val writing = checkNotNull(app.journal.open).writing
        assertEquals(Pair(false, FirstOpen.Over), Pair(writing.offersHint, writing.firstOpen))

        app.services.mayAnswer.complete(Unit)
        waitUntilSo { writing.offersHint && writing.firstOpen == FirstOpen.NoteStands }
        phone.close()
    }
}

class NewAccountApplication(val services: SlowServices = SlowServices()) :
    WindmillApplication(services, services, NobodyListens, NoSeal, zoneTables = "/usr/share/zoneinfo") {

    // They sign anybody in, and keep back what the account holds until they may answer.
    class SlowServices : Network, StreamingNetwork {
        private lateinit var loopback: ServicesOnLoopback
        private val plain by lazy { PlainNetwork(loopback.origin, lostAnswers = 0) }
        private val asked = mutableSetOf<String>()
        val mayAnswer = CompletableDeferred<Unit>()
        val isAskedForAll get() = asked.size == 3

        fun start() {
            loopback = ServicesOnLoopback(emptyList())
        }

        fun close() = loopback.close()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (request.path == "/v1/auth/verify-code") {
                val opened = """{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"session of John Doe"}"""
                return ServiceAnswer(200, opened.toByteArray())
            }
            if ("/v1/sync/" !in request.path) return null

            if (request.path.endsWith("/pull")) {
                asked += request.path
                mayAnswer.await()
            }
            return plain.send(request)
        }

        override suspend fun <Made> stream(request: StreamedRequest, read: suspend (ServiceStream) -> Made): Made =
            throw AssertionError("nothing here is streamed")

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }
}
