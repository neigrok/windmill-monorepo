package works.windmill.app.events

import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Job
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.app.PhoneDevice
import works.windmill.app.phoneDevice
import works.windmill.app.storesIn
import works.windmill.core.AppBuild
import works.windmill.core.AppEvent
import works.windmill.core.Device
import works.windmill.core.HelloAnswer
import works.windmill.core.LaneName
import works.windmill.core.RestoreOutcome
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.Session
import works.windmill.system.SessionVault

class EventKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    // Takes every batch while it is there, once it has read it, and keeps by whose credential it came and what it told.
    private class Intake(var isThere: Boolean = true, private val hasRead: Job = Job().apply { complete() }) : Network {
        val isAsked = Job()
        val taken = mutableListOf<String>()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (!isThere) return null
            isAsked.complete()
            hasRead.join()

            val names = Regex("\"name\":\"(\\w+)\"").findAll(checkNotNull(request.body)).map { it.groupValues[1] }.toList()
            taken += "${request.path} by ${request.credential?.token}: ${names.joinToString()}"
            return ServiceAnswer(202, """{"accepted":${names.size}}""".toByteArray())
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private val vault by lazy { SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) } }
    private val build = AppBuild(version = "1.0.0", build = "7", release = "android-1.0.0-7", environment = "test")

    // As a process does it that starts anew, and ends once it has posted.
    private fun process(phone: PhoneDevice, network: Network, event: AppEvent?) = runBlocking {
        val events = EventKeeper(phone, network, vault, build, this)
        event?.let { events.tell(it) }
        coroutineContext.job.children.forEach { it.join() }
        events.post()
    }

    private suspend fun signIn(phone: PhoneDevice) {
        vault.keep(Session("John Doe", Credential("first-token")))
        phone.Lane().ask { device ->
            device.beginSignIn("John Doe", "John", "john@example.com", listOf("John Doe"))
            device.hearFirstHellos("John Doe", LaneName.entries.map { HelloAnswer(it, answer = null) }, listOf("John Doe"))
        }
    }

    @Test
    fun `what was done signed out goes without a credential, and a person's with their own`() {
        val intake = Intake()
        val phone = phoneDevice(folder.root)
        process(phone, intake, AppEvent.AuthRestore(RestoreOutcome.ANONYMOUS, isNewPhone = false))

        runBlocking { signIn(phone) }
        process(phoneDevice(folder.root), intake, AppEvent.AuthRestore(RestoreOutcome.SIGNED_IN, isNewPhone = false))
        val expected = listOf("/v1/events by null: auth_restore", "/v1/events by first-token: auth_restore")
        assertEquals(expected, intake.taken)
    }

    @Test
    fun `all that waits goes at once, one batch after another`() = runBlocking {
        val intake = Intake()
        val events = EventKeeper(phoneDevice(folder.root), intake, vault, build, this)
        repeat(60) { events.tell(AppEvent.AuthCodeRequested) }
        coroutineContext.job.children.forEach { it.join() }

        events.post()
        assertEquals(listOf(50, 10), intake.taken.map { it.split(", ").size })
    }

    @Test
    fun `what happened goes as the app is left, also while its stores still open`() = runBlocking {
        val intake = Intake()
        val storesOpen = CountDownLatch(1)
        val opening = {
            storesOpen.await(30, TimeUnit.SECONDS)
            Device(storesIn(folder.root))
        }
        val events = EventKeeper(PhoneDevice(opening) { throw AssertionError(it.call) }, intake, vault, build, this)

        events.tell(AppEvent.AuthCodeRequested)
        events.begin()
        yield()
        events.end()
        yield()
        storesOpen.countDown()

        coroutineContext.job.children.forEach { it.join() }
        assertEquals(listOf("/v1/events by null: auth_code_requested"), intake.taken)
    }

    @Test
    fun `a request under way as the app is left is heard to its end, and what happened meanwhile follows it`() = runBlocking {
        val hasRead = Job()
        val intake = Intake(hasRead = hasRead)
        val events = EventKeeper(phoneDevice(folder.root), intake, vault, build, this)
        events.tell(AppEvent.AuthCodeRequested)
        events.begin()
        intake.isAsked.join()

        events.tell(AppEvent.AuthRestore(RestoreOutcome.ANONYMOUS, isNewPhone = false))
        events.end()
        yield()
        hasRead.complete()

        coroutineContext.job.children.forEach { it.join() }
        assertEquals(listOf("/v1/events by null: auth_code_requested", "/v1/events by null: auth_restore"), intake.taken)
    }

    @Test
    fun `what found no network waits for the next process`() {
        val intake = Intake(isThere = false)
        process(phoneDevice(folder.root), intake, AppEvent.AuthCodeRequested)
        assertEquals(emptyList<String>(), intake.taken)

        intake.isThere = true
        process(phoneDevice(folder.root), intake, event = null)
        assertEquals(listOf("/v1/events by null: auth_code_requested"), intake.taken)
    }

    @Test
    fun `a person whose credential is gone sends nothing`() {
        val phone = phoneDevice(folder.root)
        runBlocking {
            signIn(phone)
            vault.end("John Doe")
        }

        val intake = Intake()
        process(phone, intake, AppEvent.AuthRestore(RestoreOutcome.PAUSED, isNewPhone = false))
        assertEquals(emptyList<String>(), intake.taken)
    }
}
