package works.windmill.app.talk

import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.BrokenStores
import works.windmill.app.ServiceCalls
import works.windmill.app.StoredJournal
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.OpenedSession
import works.windmill.app.ai.AiPasses
import works.windmill.app.ai.Staying
import works.windmill.app.phoneDevice
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.core.AiFeature
import works.windmill.core.Heard
import works.windmill.core.TalkHeard
import works.windmill.core.TalkPhase
import works.windmill.system.Credential
import works.windmill.system.Seal
import works.windmill.system.SessionVault

class TalkKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    // A phone whose person has turned Talk on, with its keeper.
    private inner class Talking(origin: String, scope: CoroutineScope) : Staying {
        private val phone = phoneDevice(folder.root)
        private val lane = phone.Lane()
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        private val service = PlayedTalk(PlainNetwork(origin, lostAnswers = 0))
        private val passes = AiPasses(phone, lane, service, vault, { }, scope)
        private val line = TalkLine(service, service, passes, ServiceCalls(service, { }), vault)
        private val driver = Driver(phone, service, vault::holding, { }, scope)
        private val account = AccountKeeper(phone, service, vault, { }, { }, BrokenStores(phone, { }, scope), { }, { }, scope)
        val microphone = PlayedMicrophone()
        val stays = CopyOnWriteArrayList<String>()
        val keeper = TalkKeeper(phone, microphone, line, this, ::readInRoom, { }, scope)
        val door get() = service.doors.last()

        // Whether the journal's room reads what was written, or is not done with it yet.
        val roomReads = MutableStateFlow(true)

        private suspend fun readInRoom() {
            roomReads.first { it }
        }

        override fun begin() {
            stays += "begins"
        }

        override fun end() {
            stays += "ends"
        }

        suspend fun begins() {
            driver.start()
            driver.hear(Heard.InFront)
            val john = OpenedSession("John Doe", Credential("session of John Doe"), name = "John", email = "john@example.com")
            assertTrue(account.signIn(john))
            lane.ask { it.answerAi(AiFeature.TALK, true) }
        }

        suspend fun listens() {
            begins()
            keeper.press()
            until { service.doors.isNotEmpty() }
            assertEquals("wm-live.v1 under pass-1", door.asked)
            assertFalse(microphone.isOpen.value)

            door.starts()
            microphone.isOpen.first { it }
        }

        suspend fun tonight(): String {
            val journal = StoredJournal(phone)

            return checkNotNull(journal.read()).words(journal.today())
        }
    }

    private suspend fun until(isSo: suspend () -> Boolean) = withTimeout(30_000) {
        while (!isSo()) delay(10)
    }

    private fun talking(test: suspend Talking.() -> Unit) = runBlocking {
        ServicesOnLoopback(emptyList()).use { services ->
            Talking(services.origin, this).test()
        }
        coroutineContext.job.cancelChildren()
    }

    @Test
    fun `a sound waits until the one before has left the phone, and what was said stands on tonight's page`() = talking {
        listens()
        door.slows(true)
        for (mark in 1..3) microphone.hears(mark.toByte())
        delay(300)
        assertEquals(listOf("sound 1"), door.given)

        door.slows(false)
        until { door.given.size == 3 }
        assertEquals(listOf("sound 1", "sound 2", "sound 3"), door.given)

        door.writes(turn = 1, "Big task")
        until { tonight() == "Big task" }
        keeper.hear(TalkHeard.Ended)
        until { door.given.last() == "end" }
        door.completes("Big task")
        keeper.finish()

        assertEquals(TalkPhase.ENDED, keeper.shown.first { it.phase == TalkPhase.ENDED }.phase)
        door.isClosed.first { it }
        assertEquals("Big task" to listOf("begins", "ends"), tonight() to stays)
    }

    @Test
    fun `the room reads what was written before anybody is told of it, and what is heard after an end is no part of the take`() = talking {
        listens()
        roomReads.value = false
        door.writes(turn = 1, "Big task")
        until { tonight() == "Big task" }

        // Both are here before the keeper takes the next of what happened.
        keeper.hear(TalkHeard.Ended)
        microphone.hears(1)
        delay(300)
        assertEquals("", keeper.shown.value.page?.saved)

        roomReads.value = true
        until { door.given.isNotEmpty() }
        assertEquals(listOf("end") to "Big task", door.given to keeper.shown.first { it.phase == TalkPhase.ENDING }.page?.saved)
    }

    @Test
    fun `whoever leaves the app is heard no more, and nothing that still waited for the network goes out`() = talking {
        listens()
        door.slows(true)
        microphone.hears(1)
        microphone.hears(2)
        until { door.given.size == 1 }

        keeper.hear(TalkHeard.LeftFront)
        microphone.isOpen.first { !it }
        door.slows(false)
        until { door.given.last() == "end" }
        assertEquals(listOf("sound 1", "end"), door.given)
        assertEquals(listOf("begins"), stays)

        door.completes("Big task")
        keeper.finish()
        assertEquals(listOf("sound 1", "end"), door.given)
        assertEquals("Big task" to listOf("begins", "ends"), tonight() to stays)
    }

    @Test
    fun `the microphone opens once it is closed, also for a take after one that never came to it`() = talking {
        listens()
        microphone.slows(true)
        keeper.hear(TalkHeard.Ended)
        until { door.given == listOf("end") }
        door.completes("")
        until { keeper.shown.value.phase == TalkPhase.ENDED }

        keeper.press()
        until { keeper.shown.value.listening != null }
        keeper.hear(TalkHeard.Ended)
        until { keeper.shown.value.listening == null }
        keeper.press()
        until { keeper.shown.value.listening != null }
        delay(300)
        val whileItCloses = microphone.turns.toList()

        microphone.slows(false)
        microphone.hears(1)
        assertEquals(listOf("opens") to listOf("opens", "closes", "opens"), whileItCloses to microphone.turns.toList())
    }

    @Test
    fun `the question for the microphone is one screen's alone, and goes with its press`() = talking {
        microphone.isAllowed = false
        begins()
        keeper.press()
        keeper.question.first { it }
        assertEquals(listOf(true, false), listOf(keeper.takeQuestion(), keeper.takeQuestion()))

        keeper.hear(TalkHeard.LeftFront)
        keeper.shown.first { !it.isChecking }
        keeper.press()
        keeper.question.first { it }
        keeper.hear(TalkHeard.LeftFront)
        keeper.question.first { !it }
        assertFalse(keeper.takeQuestion())

        keeper.press()
        keeper.question.first { it }
        assertTrue(keeper.takeQuestion())
        keeper.hear(TalkHeard.MicrophoneAnswered(isAllowed = true))
        until { stays == listOf("begins") }
    }
}
