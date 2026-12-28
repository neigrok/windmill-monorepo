package works.windmill.app.account

import java.io.File
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.app.StoredJournal
import works.windmill.app.WriteEnd
import works.windmill.app.phoneDevice
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.core.AccountProgress
import works.windmill.core.CountedWork
import works.windmill.core.Heard
import works.windmill.core.JoinChoice
import works.windmill.core.LaneName
import works.windmill.core.LeaveAnswer
import works.windmill.core.UnsentCount
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.Session
import works.windmill.system.SessionVault

class AccountKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    // The products' services, and the server that ends sessions beside them.
    private class Server(origin: String) : Network {
        private val services = PlainNetwork(origin, lostAnswers = 0)
        val ended = mutableListOf<String?>()
        var isThere = true

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (!isThere) return null
            if (request.path != "/v1/auth/logout") return services.send(request)

            ended += request.credential?.token
            return ServiceAnswer(204, ByteArray(0))
        }
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    // The app of one process, without its screens.
    private inner class App(network: Network, scope: CoroutineScope) {
        private val phone = phoneDevice(folder.root)
        val cleared = mutableListOf<LaneName>()
        val vault = SessionVault(File(folder.root, "sessions"), NoSeal) { throw AssertionError(it.word) }
        val account = AccountKeeper(phone, network, vault, cleared::add, { }, scope)
        val driver = Driver(phone, network, vault::holding, { }, scope)

        suspend fun starts() {
            account.resume()
            driver.start()
            driver.hear(Heard.InFront)
        }

        suspend fun signsIn(account: String): AccountProgress {
            assertTrue(this.account.signIn(session(account)))
            return rests()
        }

        suspend fun rests(): AccountProgress = withTimeout(30_000) {
            while (account.progress == null) delay(20)
            checkNotNull(account.progress)
        }

        suspend fun words(): String = checkNotNull(StoredJournal(phone).read()).words(DAY)

        suspend fun writes(words: String) =
            assertEquals(WriteEnd.Written, checkNotNull(StoredJournal(phone).read()).save(DAY, words, over = words()))
    }

    private fun played(test: suspend CoroutineScope.(ServicesOnLoopback, Server) -> Unit) = runBlocking {
        ServicesOnLoopback(emptyList()).use { services -> test(services, Server(services.origin)) }
        coroutineContext.job.cancelChildren()
    }

    private suspend fun until(holds: suspend () -> Boolean) = withTimeout(30_000) {
        while (!holds()) delay(50)
    }

    private suspend fun ServicesOnLoopback.pages() =
        withContext(Dispatchers.IO) { records("journal") }.count { " page " in it }

    @Test
    fun `what was written signed out goes to the account, leaves with it, and is there when it returns`() =
        played { services, server ->
            val app = App(server, this)
            app.writes("Big task")
            app.starts()
            assertEquals(AccountProgress.Rests, app.rests())

            assertEquals(AccountProgress.Rests, app.signsIn("John Doe"))
            until { services.pages() == 1 }

            app.account.leave("John Doe")
            assertEquals(AccountProgress.AsksToLeave(NOTHING_WAITS), app.rests())
            app.account.answer(LeaveAnswer.KEEP)
            assertEquals(AccountProgress.Rests, app.rests())
            assertEquals("", app.words())
            assertEquals(listOf(LaneName.ROADMAP, LaneName.JOURNAL, LaneName.GYM), app.cleared)
            until { server.ended == listOf<String?>("session of John Doe") }
            assertEquals(emptyList<Session>(), app.vault.sessions())

            assertEquals(AccountProgress.Rests, app.signsIn("John Doe"))
            until { app.words() == "Big task" }
        }

    @Test
    fun `work beside an account that holds some is asked about, and a discard leaves the account's alone`() =
        played { services, server ->
            val app = App(server, this)
            app.starts()
            app.signsIn("John Doe")
            app.writes("Big task")
            until { services.pages() == 1 }
            app.account.leave("John Doe")
            app.rests()
            app.account.answer(LeaveAnswer.KEEP)
            app.rests()

            app.writes("Small task")
            val asked = CountedWork(LaneName.JOURNAL, records = mapOf("page" to 1uL), drafts = 0uL)
            val asks = app.signsIn("John Doe") as AccountProgress.Asks
            assertEquals(listOf(asked), asks.asked)
            app.account.answer(JoinChoice.DISCARD)
            assertEquals(AccountProgress.Rests, app.rests())
            until { app.words() == "Big task" }
        }

    @Test
    fun `a session stays owed to a server out of reach, and is ended once it is there, by the next process too`() =
        played { _, server ->
            val app = App(server, this)
            app.starts()
            app.signsIn("John Doe")
            app.account.leave("John Doe")
            app.rests()
            server.isThere = false
            app.account.answer(LeaveAnswer.KEEP)
            assertEquals(AccountProgress.Rests, app.rests())
            delay(200)
            assertEquals(listOf("session of John Doe"), app.vault.ended().map(Credential::token))

            server.isThere = true
            val next = App(server, this)
            next.starts()
            next.account.endSessions()
            until { next.vault.ended().isEmpty() }
            assertEquals(listOf<String?>("session of John Doe"), server.ended)
        }

    @Test
    fun `whoever stays after the question is signed in as before`() = played { services, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        app.account.leave("John Doe")
        app.rests()

        app.account.goOnAsBefore()
        assertEquals(AccountProgress.Rests, app.rests())
        app.writes("Big task")
        until { services.pages() == 1 }
        assertEquals(listOf("John Doe"), app.vault.sessions()?.map(Session::account))
    }

    @Test
    fun `nobody signs in whose credential cannot be written, and the session is ended`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.rests()

        val shut = SessionVault(File(folder.root, "nowhere/sessions"), NoSeal) { }
        val account = AccountKeeper(phoneDevice(folder.newFolder()), server, shut, { }, { }, this)
        assertFalse(account.signIn(session("John Doe")))
        until { server.ended == listOf<String?>("session of John Doe") }
        assertEquals(null, account.progress)
    }

    private companion object {
        val DAY: LocalDate = LocalDate.parse("2026-01-01")
        val NOTHING_WAITS = listOf(LaneName.ROADMAP, LaneName.JOURNAL, LaneName.GYM)
            .map { UnsentCount(it, changes = 0uL, refused = 0uL, drafts = 0uL) }

        fun session(account: String) = Session(account, Credential("session of $account"), name = "John", email = "john@example.com")
    }
}
