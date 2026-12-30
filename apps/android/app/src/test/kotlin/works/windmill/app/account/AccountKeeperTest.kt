package works.windmill.app.account

import java.io.File
import java.io.IOException
import java.time.LocalDate
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.BrokenStores
import works.windmill.app.Page
import works.windmill.app.PhoneDevice
import works.windmill.app.StoredJournal
import works.windmill.app.WriteEnd
import works.windmill.app.inAll
import works.windmill.app.person
import works.windmill.app.phoneDevice
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.core.AccountProgress
import works.windmill.core.AccountWaiting
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.ClientOperation
import works.windmill.core.CountedWork
import works.windmill.core.DeletionStep
import works.windmill.core.Heard
import works.windmill.core.JoinChoice
import works.windmill.core.LaneName
import works.windmill.core.LeaveAnswer
import works.windmill.core.NotClosed
import works.windmill.core.RestoreOutcome
import works.windmill.core.SignInDoor
import works.windmill.core.SignInOutcome
import works.windmill.core.StoreOnPhone
import works.windmill.core.UnsentCount
import works.windmill.shell.DeletionRefusal
import works.windmill.shell.PlanCharge
import works.windmill.shell.Shop
import works.windmill.system.Credential
import works.windmill.system.Method
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.Session
import works.windmill.system.SessionVault

class AccountKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    // The products' services, and the server that ends sessions beside them.
    private class Server(origin: String) : Network {
        private val services = PlainNetwork(origin, lostAnswers = 0)
        val ended = mutableListOf<String?>()
        var isThere = true

        // What was asked of the account itself, with the session it was asked with, and what comes of it.
        val asked = mutableListOf<String>()
        var answers: suspend (Method) -> ServiceAnswer? = { null }

        // What it says of the plan of whoever's session asks.
        var plan: suspend (Credential?) -> ServiceAnswer? = { null }

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (request.path == "/v1/subscription") return plan(request.credential)
            if (request.path == "/v1/me") {
                asked += "${request.method} ${request.body.orEmpty()} by ${request.credential?.token}"
                return answers(request.method)
            }
            if (!isThere) return null
            if (request.path != "/v1/auth/logout") return services.send(request)

            ended += request.credential?.token
            return ServiceAnswer(204, ByteArray(0))
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? =
            if (isThere) services.open(path, credential) else null
    }

    // Tells by whose session each socket opens, and as it closes. One of them may bring a text though it is closed.
    private class Overheard(private val server: Server, private val scope: CoroutineScope) : Network by server {
        val told = mutableListOf<String>()
        val brought = mutableListOf<Channel<String>>()

        override suspend fun open(path: String, credential: Credential): ServiceSocket? {
            val socket = server.open(path, credential) ?: return null
            val texts = Channel<String>(Channel.UNLIMITED)
            scope.launch { for (text in socket.said) texts.trySend(text) }
            told += "${credential.token} opens"
            brought += texts

            return object : ServiceSocket by socket {
                override val said = texts

                override fun close() {
                    socket.close()
                    told += "${credential.token} closes"
                }
            }
        }
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    // The phone's key, which may be out of reach for a while.
    private class FailingSeal : Seal {
        var isInReach = true

        override fun close(bytes: ByteArray) = if (isInReach) bytes else throw IOException()

        override fun open(closed: ByteArray) = if (isInReach) closed else throw IOException()
    }

    // The app of one process, without its screens.
    private inner class App(
        network: Network,
        private val scope: CoroutineScope,
        seal: Seal = NoSeal,
        root: File = folder.root,
        val phone: PhoneDevice = phoneDevice(root),
    ) {
        val cleared = mutableListOf<LaneName>()
        val told = mutableListOf<AppEvent>()
        val readAgain = mutableSetOf<LaneName>()
        var timesRested = 0
        var asItClears: suspend () -> Unit = { }
        val vault = SessionVault({ File(root, "sessions") }, seal) { if (seal === NoSeal) throw AssertionError(it.word) }
        val account = AccountKeeper(phone, network, vault, ::clears, readAgain::add, BrokenStores(phone, { }, scope), told::add, { timesRested++ }, scope)
        val driver = Driver(phone, network, vault::holding, { }, scope)

        private suspend fun clears(lane: LaneName) {
            cleared += lane
            asItClears()
        }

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
            app.readAgain.clear()
            app.account.answer(LeaveAnswer.KEEP)
            assertEquals(AccountProgress.Rests, app.rests())
            assertEquals("", app.words())
            until { app.readAgain == LaneName.entries.toSet() }
            assertEquals(listOf(LaneName.ROADMAP, LaneName.JOURNAL, LaneName.GYM), app.cleared)
            until { server.ended == listOf<String?>("session of John Doe") }
            assertEquals(emptyList<Session>(), app.vault.sessions())

            assertEquals(AccountProgress.Rests, app.signsIn("John Doe"))
            until { app.words() == "Big task" }
            assertEquals(4, app.timesRested)
        }

    @Test
    fun `an account is backed up once its services have all that was made`() = played { services, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        app.account.look()
        assertEquals(true, app.account.isBackedUp)

        server.isThere = false
        app.writes("Big task")
        app.account.look()
        assertEquals(false, app.account.isBackedUp)

        server.isThere = true
        app.driver.hear(Heard.NetworkBack)
        until { services.pages() == 1 }
        until {
            app.account.look()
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
    fun `the sockets of an account close before the next one's open, and what still comes over them reaches nobody`() =
        played { _, server ->
            val overheard = Overheard(server, this)
            val app = App(overheard, this)
            app.starts()
            app.signsIn("John Doe")
            until { overheard.told.size == 3 }

            app.leaves("John Doe")
            app.rests()
            app.account.answer(LeaveAnswer.KEEP)
            assertEquals(AccountProgress.Rests, app.rests())
            app.signsIn("Jane Doe")
            until { overheard.told.count { it == "session of Jane Doe opens" } == 3 }

            // Whoever took it in would fail to read it, tell of that, and let go of the socket.
            overheard.brought.take(3).forEach { it.trySend("nothing that a service says") }
            delay(500)
            val johns = List(3) { "session of John Doe opens" } + List(3) { "session of John Doe closes" }
            assertEquals(johns + List(3) { "session of Jane Doe opens" }, overheard.told)
            assertEquals("", app.words())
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
    fun `a start knows where the account stands though one word is under way and another follows in the same moment`() = played { _, server ->
        val app = App(server, this)
        app.account.goOnAsBefore()
        val resumed = launch(start = CoroutineStart.UNDISPATCHED) { app.account.resume() }
        app.account.goOnAsBefore()

        withTimeout(30_000) { resumed.join() }
        assertEquals(AccountProgress.Rests, app.rests())
    }

    @Test
    fun `an answer reaches the stores though one word is under way and another follows in the same moment`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        app.leaves("John Doe")
        app.rests()

        app.leaves("John Doe")
        app.account.answer(LeaveAnswer.KEEP)
        app.account.goOnAsBefore()
        assertEquals(AccountProgress.Rests, app.rests())
        assertEquals(emptyList<Session>(), app.vault.sessions())
    }

    @Test
    fun `a word that was replaced takes no further step`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        app.leaves("John Doe")
        app.rests()

        val steps = mutableListOf<Job>()
        app.asItClears = {
            steps += currentCoroutineContext().job
            if (steps.size == 1) app.account.goOnAsBefore()
        }
        app.account.answer(LeaveAnswer.KEEP)
        until { app.account.progress == AccountProgress.Rests }
        assertEquals(listOf(LaneName.ROADMAP, LaneName.JOURNAL, LaneName.GYM), app.cleared)
        assertEquals(listOf(true, false, false), steps.map { it === steps.first() })
    }

    @Test
    fun `an account stays while its credential cannot be let go, and goes once it can`() = played { _, server ->
        val seal = FailingSeal()
        val app = App(server, this, seal)
        app.starts()
        app.signsIn("John Doe")
        app.leaves("John Doe")
        app.rests()

        seal.isInReach = false
        app.account.answer(LeaveAnswer.KEEP)
        assertEquals(AccountProgress.Failed, app.rests())
        assertEquals(emptyList<LaneName>(), app.cleared)
        assertEquals(emptyList<String?>(), server.ended)

        seal.isInReach = true
        app.account.goOnAsBefore()
        assertEquals(AccountProgress.Rests, app.rests())
        until { server.ended == listOf<String?>("session of John Doe") }
    }

    @Test
    fun `nothing is decided for an account while its credential is out of reach`() = played { _, server ->
        val first = App(server, this)
        first.starts()
        first.signsIn("John Doe")

        val seal = FailingSeal()
        seal.isInReach = false
        val next = App(server, this, seal)
        next.starts()
        assertEquals(AccountProgress.Failed, next.rests())

        seal.isInReach = true
        next.account.goOnAsBefore()
        assertEquals(AccountProgress.Rests, next.rests())
        assertEquals(listOf("John Doe"), next.vault.sessions()?.map(Session::account))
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
        val refused = OpenedSession("John Doe", Credential("nobody's"), name = "John", email = "john@example.com")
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
        val app = App(server, this, phone = phoneDevice(folder.root) { })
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
        val account = AccountKeeper(phone, server, shut, { }, { }, BrokenStores(phone, { }, this), told::add, { }, this)
        assertFalse(account.signIn(session("John Doe")))
        until { server.ended == listOf<String?>("session of John Doe") }
        assertEquals(null, account.progress)
        val failed = listOf(AppEvent.ClientError(ClientOperation.KEEP_SESSION), AppEvent.AuthSignedIn(SignInDoor.EMAIL, SignInOutcome.FAILED))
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
            AppEvent.AuthRestore(RestoreOutcome.ANONYMOUS, isNewPhone = false),
            AppEvent.AuthSignedIn(SignInDoor.EMAIL, SignInOutcome.OK),
            AppEvent.AuthSignedIn(SignInDoor.EMAIL, SignInOutcome.CANCELLED),
            AppEvent.RoomAdoptionAnswered(LaneName.JOURNAL, isAdded = true),
            AppEvent.AuthSignedIn(SignInDoor.EMAIL, SignInOutcome.OK),
        )
        until { app.told.size >= moments.size }
        assertEquals(moments, app.told)

        val next = App(server, this)
        next.starts()
        until { next.told.isNotEmpty() }
        assertEquals(listOf<AppEvent>(AppEvent.AuthRestore(RestoreOutcome.SIGNED_IN, isNewPhone = false)), next.told)
    }

    @Test
    fun `the first start on a phone that was set up from another one says so, and the next one does not`() = played { _, server ->
        val old = App(server, this)
        old.starts()
        old.signsIn("John Doe")
        old.rests()
        coroutineContext.job.children.forEach { it.cancelAndJoin() }

        val copied = folder.newFolder("new phone")
        File(folder.root, "backed_up/stores").copyRecursively(File(copied, "backed_up/stores"))
        val new = App(server, this, root = copied)
        new.starts()
        until { new.told.isNotEmpty() }
        assertEquals(listOf<AppEvent>(AppEvent.AuthRestore(RestoreOutcome.PAUSED, isNewPhone = true)), new.told)
        coroutineContext.job.children.forEach { it.cancelAndJoin() }

        val next = App(server, this, root = copied)
        next.starts()
        until { next.told.isNotEmpty() }
        assertEquals(listOf<AppEvent>(AppEvent.AuthRestore(RestoreOutcome.PAUSED, isNewPhone = false)), next.told)
    }

    @Test
    fun `a sign-in that finds no server is told as failed, and the start that ends it finds its person`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.writes("Big task")
        server.isThere = false
        app.signsIn("John Doe")
        val failed = listOf(AppEvent.AuthRestore(RestoreOutcome.ANONYMOUS, isNewPhone = false), AppEvent.AuthSignedIn(SignInDoor.EMAIL, SignInOutcome.FAILED))
        assertEquals(failed, app.told)

        server.isThere = true
        val next = App(server, this)
        next.starts()
        assertEquals(listOf<AppEvent>(AppEvent.AuthRestore(RestoreOutcome.SIGNED_IN, isNewPhone = false)), next.told)
    }

    @Test
    fun `what a sign-out counts is every room's changes, what was refused and what is still typed`() {
        val rooms = listOf(
            UnsentCount(LaneName.JOURNAL, changes = 1uL, refused = 10uL, drafts = 100uL),
            UnsentCount(LaneName.GYM, changes = 2uL, refused = 20uL, drafts = 200uL),
        )
        assertEquals(333, rooms.inAll())
    }

    @Test
    fun `a sign-out whose credential cannot be let go is told as refused, until it is tried again`() = played { _, server ->
        val seal = FailingSeal()
        val app = App(server, this, seal)
        app.starts()
        app.signsIn("John Doe")

        // Whose account it is stands on their pages, and in nothing that is printed.
        assertEquals("john@example.com", app.account.person?.email)
        assertFalse("john@example.com" in "${app.told} ${app.account.whose}")

        val sheet = app.leaves("John Doe")
        app.rests()
        seal.isInReach = false
        app.account.answer(LeaveAnswer.KEEP)
        assertEquals(AccountProgress.Failed, app.rests())
        until { sheet.isCompleted }
        val moments = listOf(
            AppEvent.AuthRestore(RestoreOutcome.ANONYMOUS, isNewPhone = false),
            AppEvent.AuthSignedIn(SignInDoor.EMAIL, SignInOutcome.OK),
            AppEvent.AuthSignOutRefused,
        )
        assertEquals(moments, app.told)
        assertTrue(app.account.couldNotLeave)

        seal.isInReach = true
        app.leaves("John Doe")
        assertFalse(app.account.couldNotLeave)
    }

    @Test
    fun `a deleted account goes from the phone once its server closed it`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        app.writes("Big task")

        server.answers = { CLOSED }
        app.account.delete("John Doe")
        assertEquals(AccountProgress.Rests, app.rests())
        assertEquals(listOf(DELETION), server.asked)
        assertEquals("", app.words())
        assertEquals(listOf(LaneName.ROADMAP, LaneName.JOURNAL, LaneName.GYM), app.cleared)
        assertEquals(emptyList<Session>(), app.vault.sessions())
        assertEquals(Whose.Phones, app.account.whose)
        assertTrue(app.account.hasLeft)
        assertEquals(CLOSES, app.account.closedUntil)

        app.signsIn("John Doe")
        assertEquals(null, app.account.closedUntil)
    }

    @Test
    fun `until when a deleted account comes back stands over the end of the app, until its person has read it`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        server.answers = { CLOSED }
        app.account.delete("John Doe")
        app.rests()

        val next = App(server, this)
        next.starts()
        assertEquals(CLOSES to true, next.account.closedUntil to next.account.hasLeft)

        // Nothing sends them back there once they have gone on.
        next.account.followLeaving()
        next.account.goOnAsBefore()
        next.rests()
        assertFalse(next.account.hasLeft)

        next.account.forgetClosedUntil()
        assertEquals(null, next.account.closedUntil)
        until { next.phone.Lane().ask { it.closedUntil() }.epochMillis == null }
        val last = App(server, this)
        last.starts()
        assertEquals(null to false, last.account.closedUntil to last.account.hasLeft)
    }

    // The pages go back to where nobody is needed only where nobody left them, so a moment between the two would send them there.
    @Test
    fun `nobody is ever seen as gone before it is said that they left`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")

        val saysSo = async {
            while (app.account.whose is Whose.Persons) yield()
            app.account.hasLeft
        }
        server.answers = { CLOSED }
        app.account.delete("John Doe")
        assertEquals(true, saysSo.await())
    }

    // The server says so once, so whatever else is said meanwhile waits for it.
    @Test
    fun `what the server says to a deletion is heard though another word is said while it is on its way`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        app.writes("Big task")
        val answer = CompletableDeferred<ServiceAnswer>()
        server.answers = { answer.await() }

        app.account.delete("John Doe")
        until { server.asked.isNotEmpty() }
        app.account.goOnAsBefore()
        delay(200)
        answer.complete(CLOSED)
        assertEquals(AccountProgress.Rests, app.rests())
        assertEquals(listOf(DELETION), server.asked)
        assertEquals("", app.words())
        assertEquals(Whose.Phones, app.account.whose)
    }

    @Test
    fun `a closed account stays while its credential cannot be let go, and goes as the person comes back`() = played { _, server ->
        val seal = FailingSeal()
        val app = App(server, this, seal)
        app.starts()
        app.signsIn("John Doe")
        app.writes("Big task")
        server.answers = {
            seal.isInReach = false
            CLOSED
        }

        app.account.delete("John Doe")
        assertEquals(AccountProgress.Failed, app.rests())
        assertEquals("Big task", app.words())
        assertEquals(CLOSES to true, app.account.closedUntil to app.account.isStillHere)

        // The next process knows it before its first page is drawn.
        val next = App(server, this, seal)
        next.account.resume()
        assertEquals(CLOSES to true, next.account.closedUntil to next.account.isStillHere)
        assertEquals(AccountProgress.Failed, next.rests())

        seal.isInReach = true
        next.account.lookAgain()
        assertEquals(AccountProgress.Rests, next.rests())
        assertEquals(CLOSES to false, next.account.closedUntil to next.account.isStillHere)
        assertEquals(listOf(DELETION), server.asked)
        assertEquals("", next.words())
        assertEquals(emptyList<Session>(), next.vault.sessions())
    }

    @Test
    fun `a deletion that the phone could not begin asks nothing, and goes on as its person tries again`() = played { _, server ->
        val first = App(server, this)
        first.starts()
        first.signsIn("John Doe")

        val seal = FailingSeal()
        seal.isInReach = false
        val next = App(server, this, seal)
        next.starts()
        next.rests()
        val deletion = DeletionKeeper(next.phone, next.account, AccountDoors(server, next.told::add), next.vault, next.told::add)
        deletion.standOn(Page.DeleteAccount)
        assertEquals(null, deletion.refusal)
        deletion.delete()
        assertEquals(AccountProgress.Failed, next.rests())
        assertEquals(DeletionRefusal.NotBegun, deletion.refusal)
        assertEquals(emptyList<String>(), server.asked)

        seal.isInReach = true
        server.answers = { CLOSED }
        deletion.delete()
        assertEquals(AccountProgress.Rests, next.rests())
        assertEquals(listOf(DELETION), server.asked)

        val steps = next.told.filterIsInstance<AppEvent.AccountDelete>().map { it.step }
        assertEquals(listOf(DeletionStep.SHOWN, DeletionStep.FAILED), steps)
    }

    @Test
    fun `nobody reads the plan of whoever was here before them`() = played { _, server ->
        val app = App(server, this)
        app.starts()
        app.signsIn("John Doe")
        val deletion = DeletionKeeper(app.phone, app.account, AccountDoors(server, app.told::add), app.vault, app.told::add)
        val days = """"currentPeriod":{"start":1000,"end":2000},"accessUntil":null,"nextChargeAt":null,"nextCharge":null,"endedAt":null,"endReason":null"""
        val held = """{"store":"paddle","state":"active","autoRenew":true,$days}"""
        val plan = { isOn: Boolean, governing: String ->
            ServiceAnswer(200, """{"windmillOne":$isOn,"environment":"production","governing":$governing,"others":[]}""".toByteArray())
        }
        server.plan = { plan(true, held) }
        deletion.readPlan(checkNotNull(app.account.person))
        assertEquals(PlanCharge.GoesOn(listOf(Shop.Web)), deletion.plan)

        app.leaves("John Doe")
        app.rests()
        app.account.answer(LeaveAnswer.KEEP)
        app.rests()
        app.signsIn("Jane Doe")
        val answer = CompletableDeferred<ServiceAnswer>()
        server.plan = { session -> answer.await().takeIf { session?.token == "session of Jane Doe" } }
        val reading = launch { deletion.readPlan(checkNotNull(app.account.person)) }
        until { deletion.plan == PlanCharge.Loading }

        answer.complete(plan(false, "null"))
        reading.join()
        assertEquals(PlanCharge.Nothing, deletion.plan)
    }

    @Test
    fun `a deletion that no answer came to is looked into again, and nothing goes until the server says that it is closed`() =
        played { _, server ->
            val app = App(server, this)
            app.starts()
            app.signsIn("John Doe")
            app.writes("Big task")
            app.told.clear()

            app.account.delete("John Doe")
            assertEquals(AccountProgress.NotClosed(NotClosed.NO_ANSWER, isUnanswered = true), app.rests())
            val (failed, ended) = app.told
            assertEquals(ApiOperation.CLOSE_ACCOUNT to ApiFailure.TRANSPORT, (failed as AppEvent.ApiRequestFailed).let { it.operation to it.failure })
            assertEquals(AppEvent.AccountDelete(DeletionStep.FAILED), ended)
            assertEquals("Big task", app.words())

            // The session has ended, and the server does not say why.
            server.answers = { ServiceAnswer(401, ByteArray(0)) }
            app.account.lookAgain()
            val unconfirmed = AccountProgress.NotClosed(NotClosed.UNCONFIRMED, isUnanswered = false)
            assertEquals(unconfirmed, app.rests())
            assertEquals(listOf(DELETION, "GET  by session of John Doe", DELETION), server.asked)

            // What the phone asks by itself is no deletion of a person's, so it is not told as another that failed.
            assertEquals(1, app.told.count { it is AppEvent.AccountDelete })

            app.account.lookAgain()
            assertEquals(unconfirmed, app.account.progress)
            assertEquals(3, server.asked.size)
            assertEquals(null, app.account.closedUntil)
            assertEquals("Big task", app.words())
            assertEquals(listOf("John Doe"), app.vault.sessions()?.map(Session::account))
            assertEquals(emptyList<LaneName>(), app.cleared)
        }

    private companion object {
        const val DELETION = "DELETE {\"account\":\"John Doe\"} by session of John Doe"
        const val CLOSES = 1802592000000
        val CLOSED = ServiceAnswer(200, """{"closesMs":$CLOSES,"closingOn":"2027-02-14T08:00:00Z"}""".toByteArray())
        val DAY: LocalDate = LocalDate.parse("2026-01-01")
        val NOTHING_WAITS = listOf(LaneName.ROADMAP, LaneName.JOURNAL, LaneName.GYM)
            .map { UnsentCount(it, changes = 0uL, refused = 0uL, drafts = 0uL) }

        fun session(account: String) = OpenedSession(account, Credential("session of $account"), name = "John", email = "john@example.com")
    }
}
