package works.windmill.app.account

import java.io.File
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.app.BrokenStores
import works.windmill.app.PhoneDevice
import works.windmill.app.StoredJournal
import works.windmill.app.WriteEnd
import works.windmill.app.phoneDevice
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.core.AccountProgress
import works.windmill.core.AccountWaiting
import works.windmill.core.AppEvent
import works.windmill.core.ClientOperation
import works.windmill.core.CountedWork
import works.windmill.core.Heard
import works.windmill.core.JoinChoice
import works.windmill.core.LaneName
import works.windmill.core.LeaveAnswer
import works.windmill.core.RestoreOutcome
import works.windmill.core.SignInOutcome
import works.windmill.core.StoreOnPhone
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
    private inner class App(network: Network, private val scope: CoroutineScope, private val phone: PhoneDevice = phoneDevice(folder.root)) {
        val cleared = mutableListOf<LaneName>()
        val told = mutableListOf<AppEvent>()
        val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val account = AccountKeeper(phone, network, vault, cleared::add, { }, BrokenStores(phone, { }, scope), told::add, scope)
        val driver = Driver(phone, network, vault::holding, { }, scope)

        suspend fun starts() {
            account.resume()
            driver.start()
            driver.hear(Heard.InFront)
            until { told.isNotEmpty() }
        }

        suspend fun signsIn(account: String): AccountProgress {
            assertTrue(this.account.signIn(session(account)))
            return rests()
        }

        fun leaves(account: String): Job = scope.launch(start = CoroutineStart.UNDISPATCHED) { this@App.account.askToLeave(account) }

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

            app.leaves("John Doe")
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
    fun `an account is backed up once its services have all that was made`() = played { services, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        app.account.lookAtBackup()
        assertEquals(true, app.account.isBackedUp)

        server.isThere = false
        app.writes("Big task")
        app.account.lookAtBackup()
        assertEquals(false, app.account.isBackedUp)

        server.isThere = true
        app.driver.hear(Heard.NetworkBack)
        until { services.pages() == 1 }
        until {
            app.account.lookAtBackup()
            app.account.isBackedUp == true
        }
    }

    @Test
    fun `work beside an account that holds some is asked about, and a discard leaves the account's alone`() =
        played { services, server ->
            val app = App(server, this)
            app.starts()
            app.signsIn("John Doe")
            app.writes("Big task")
            until { services.pages() == 1 }
            app.leaves("John Doe")
            app.rests()
            app.account.answer(LeaveAnswer.KEEP)
            app.rests()

            app.writes("Small task")
            val firstPage = mapOf("journalState" to 1uL, "page" to 1uL)
            val asked = CountedWork(LaneName.JOURNAL, records = firstPage, drafts = 0uL)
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
            app.leaves("John Doe")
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
    fun `whoever goes from the question without a word stays signed in, and the stores go on by themselves`() =
        played { services, server ->
            val app = App(server, this)
            app.starts()
            app.signsIn("John Doe")
            val sheet = app.leaves("John Doe")
            app.rests()
            app.writes("Big task")
            delay(500)
            assertEquals(0, services.pages())

            sheet.cancel()
            until { services.pages() == 1 }
            assertEquals(AccountProgress.Rests, app.rests())
            assertEquals(listOf("John Doe"), app.vault.sessions()?.map(Session::account))
        }

    @Test
    fun `what was made since the count is asked about again, and going from that question stays too`() =
        played { services, server ->
            val app = App(server, this)
            app.starts()
            app.signsIn("John Doe")
            val sheet = app.leaves("John Doe")
            app.rests()
            app.writes("Big task")

            // Before it is counted again the service may take it, so there is none to.
            server.isThere = false
            app.account.answer(LeaveAnswer.DISCARD)
            val asksAgain = app.rests() as AccountProgress.AsksToLeave
            assertEquals(listOf(0uL, 1uL, 0uL), asksAgain.unsent.map(UnsentCount::changes))
            assertTrue(sheet.isActive)

            server.isThere = true
            sheet.cancel()
            until { services.pages() == 1 }
            assertEquals("Big task", app.words())
        }

    @Test
    fun `an answer stands though its sheet goes with the tap`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        val sheet = app.leaves("John Doe")
        app.rests()

        app.account.answer(LeaveAnswer.KEEP)
        sheet.cancel()
        until { app.vault.sessions()?.isEmpty() == true }
        assertEquals(AccountProgress.Rests, app.rests())
    }

    @Test
    fun `a second tap on an answer says nothing more`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        val sheet = app.leaves("John Doe")
        app.rests()

        app.account.answer(LeaveAnswer.KEEP)
        app.account.answer(LeaveAnswer.KEEP)
        assertEquals(AccountProgress.Rests, app.rests())
        app.account.answer(LeaveAnswer.DISCARD)
        assertEquals(AccountProgress.Rests, app.rests())
        until { sheet.isCompleted && server.ended.isNotEmpty() && app.vault.ended().isEmpty() }
        assertEquals(listOf<String?>("session of John Doe"), server.ended)
    }

    @Test
    fun `a credential that is refused is let go of, and no start greets a service with it`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.writes("Big task")
        val refused = Session("John Doe", Credential("nobody's"), name = "John", email = "john@example.com")
        assertTrue(app.account.signIn(refused))
        assertEquals(AccountProgress.Waits(AccountWaiting.CREDENTIAL), app.rests())
        assertEquals(emptyList<Session>(), app.vault.sessions())

        val next = App(server, this)
        next.starts()
        assertEquals(AccountProgress.Rests, next.rests())
        assertEquals("Big task", next.words())
    }

    @Test
    fun `a sign-in that broken stores held up begins once each was set aside, by its person's word`() = played { _, server ->
        for (store in listOf("gym", "phone")) {
            val files = folder.newFolder("backed_up", "stores", store)
            File(files, "$store.db").writeText("Original entity ".repeat(100))
        }
        val app = App(server, this, phoneDevice(folder.root) { })
        val shut = AccountProgress.Shut(listOf(StoreOnPhone.GYM))
        app.starts()
        assertEquals(shut, app.rests())
        assertEquals(shut, app.signsIn("John Doe"))
        assertTrue(app.account.isJoining)

        assertEquals(null, app.account.stores.asked)

        app.account.tryAgain()
        until { app.account.stores.asked == StoreOnPhone.GYM }
        app.account.stores.leave()
        assertEquals(shut, app.account.progress)
        app.account.tryAgain()
        until { app.account.stores.asked == StoreOnPhone.GYM }
        app.account.stores.setAside()
        until { app.account.progress == AccountProgress.Shut(listOf(StoreOnPhone.PHONE)) }
        app.account.tryAgain()
        until { app.account.stores.asked == StoreOnPhone.PHONE }
        app.account.stores.setAside()
        until { app.account.progress == AccountProgress.Rests }
        assertEquals(AccountProgress.Rests, app.rests())
        assertEquals(Whose.Persons(Person("John Doe", "John", "john@example.com", isPaused = false)), app.account.whose)
    }

    @Test
    fun `nobody signs in whose credential cannot be written, and the session is ended`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.rests()

        val told = mutableListOf<AppEvent>()
        val shut = SessionVault({ File(folder.root, "nowhere/sessions") }, NoSeal) { }
        val phone = phoneDevice(folder.newFolder())
        val account = AccountKeeper(phone, server, shut, { }, { }, BrokenStores(phone, { }, this), told::add, this)
        assertFalse(account.signIn(session("John Doe")))
        until { server.ended == listOf<String?>("session of John Doe") }
        assertEquals(null, account.progress)
        val failed = listOf(AppEvent.ClientError(ClientOperation.KEEP_SESSION), AppEvent.AuthSignedIn(SignInOutcome.FAILED))
        assertEquals(failed, told)
    }

    @Test
    fun `each moment of an account is told once, as it came out`() = played { services, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        app.writes("Big task")
        until { services.pages() == 1 }
        app.leaves("John Doe")
        app.rests()
        app.account.answer(LeaveAnswer.KEEP)
        app.rests()

        app.writes("Small task")
        app.signsIn("John Doe")
        app.account.turnAway()
        app.rests()
        app.signsIn("John Doe")
        app.account.answer(JoinChoice.ADD)
        app.rests()

        val moments = listOf(
            AppEvent.AuthRestore(RestoreOutcome.ANONYMOUS),
            AppEvent.AuthSignedIn(SignInOutcome.OK),
            AppEvent.AuthSignedIn(SignInOutcome.CANCELLED),
            AppEvent.RoomAdoptionAnswered(LaneName.JOURNAL, isAdded = true),
            AppEvent.AuthSignedIn(SignInOutcome.OK),
        )
        until { app.told.size >= moments.size }
        assertEquals(moments, app.told)

        val next = App(server, this)
        next.starts()
        until { next.told.isNotEmpty() }
        assertEquals(listOf<AppEvent>(AppEvent.AuthRestore(RestoreOutcome.SIGNED_IN)), next.told)
    }

    private companion object {
        val DAY: LocalDate = LocalDate.parse("2026-01-01")
        val NOTHING_WAITS = listOf(LaneName.ROADMAP, LaneName.JOURNAL, LaneName.GYM)
            .map { UnsentCount(it, changes = 0uL, refused = 0uL, drafts = 0uL) }

        fun session(account: String) = Session(account, Credential("session of $account"), name = "John", email = "john@example.com")
    }
}
