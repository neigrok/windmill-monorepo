package works.windmill.app.account

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.runEmptyComposeUiTest
import java.io.File
import java.io.IOException
import java.util.concurrent.CountDownLatch
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import works.windmill.app.ArrivalKeeper
import works.windmill.app.BrokenStores
import works.windmill.app.NoTraining
import works.windmill.app.Page
import works.windmill.app.Pages
import works.windmill.app.ServiceCalls
import works.windmill.app.StoredArrival
import works.windmill.app.UpdateKeeper
import works.windmill.app.Windmill
import works.windmill.app.person
import works.windmill.app.phoneDevice
import works.windmill.app.remembersNothing
import works.windmill.app.shows
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.app.tap
import works.windmill.core.AccountProgress
import works.windmill.core.AppEvent
import works.windmill.core.Heard
import works.windmill.core.LeaveAnswer
import works.windmill.core.SignInDoor
import works.windmill.core.SignInOutcome
import works.windmill.pictures.waitUntilSo
import works.windmill.shell.Room
import works.windmill.shell.SignInOffer
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.KeySigning
import works.windmill.system.MadeKey
import works.windmill.system.Method
import works.windmill.system.Network
import works.windmill.system.PhoneKeys
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.Session
import works.windmill.system.SessionVault
import works.windmill.system.VaultFault

// The stores and the products' services are real here. Google's services on the phone and the accounts service's doors for a key are played.
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class RestoreKeyKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    private class Key(val id: String, val handle: String)

    // Google's services of one phone, and the one key that they hold there.
    private class PlayedGoogle(var key: Key? = null, private val isInCloud: Boolean = true) : PhoneKeys {
        val asked = mutableListOf<String>()
        var isThere = true
        var isReady = true
        var letsGo = true
        private var timesMade = 0

        // Until when they do not say that it is done.
        var ends: CompletableDeferred<Unit>? = null

        override suspend fun make(request: String): MadeKey? {
            asked += "make"
            ends?.await()
            if (!isThere) return null

            timesMade += 1
            val made = Key("key $timesMade", JSONObject(request).getJSONObject("user").getString("id"))
            key = made
            return MadeKey("""{"id":"${made.id}","response":{}}""", isInCloud)
        }

        override suspend fun sign(request: String): KeySigning {
            asked += "sign"
            ends?.await()
            if (!isReady) return KeySigning.NotYet

            return key?.let { KeySigning.Signed("""{"id":"${it.id}","response":{"userHandle":"${it.handle}"}}""") } ?: KeySigning.Nothing
        }

        override suspend fun forget(): Boolean {
            asked += "forget"
            ends?.await()
            if (letsGo) key = null

            return letsGo
        }
    }

    // The accounts service keeps the last key of each session, and lets nobody in by the key of one that has ended.
    private class Server(origin: String) : Network {
        private val services = PlainNetwork(origin, lostAnswers = 0)
        private val keys = mutableMapOf<String, String>()
        val ended = mutableListOf<String>()

        // The session that a key opens.
        var session = "session of John Doe"
        var isThere = true
        var hasDoors = true
        var isAnyoneLetIn = false

        // Until when a key is on its way, whether it arrives or not.
        var arrives: CompletableDeferred<Unit>? = null
        var isOnItsWay = false

        val opens: List<String> get() = keys.values.toList()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (request.path == "/v1/me/restore-key") {
                isOnItsWay = true
                arrives?.await()
                isOnItsWay = false
            }
            if (!isThere) return null
            if (!request.path.startsWith("/v1/")) return services.send(request)
            if (request.path == "/v1/auth/logout") {
                val left = checkNotNull(request.credential).token
                ended += left
                keys -= left
                return answer(204)
            }
            if (!hasDoors) return answer(404)

            return when (request.path) {
                "/v1/me/restore-key" -> {
                    assertEquals(Method.PUT, request.method)
                    keys[checkNotNull(request.credential).token] = key(request)
                    answer(204)
                }
                "/v1/auth/restore/challenge" -> answer(201, """{"challenge":"first-words"}""")
                "/v1/auth/restore" -> {
                    if (key(request) !in keys.values) return answer(401, """{"code":"restore-key-refused"}""")

                    isAnyoneLetIn = true
                    answer(200, """{"user":{"id":"John Doe","name":"John","email":"john@example.com"},"session":"$session"}""")
                }
                else -> throw AssertionError("nobody asks for ${request.path} here")
            }
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null

        private fun key(request: ServiceRequest) = JSONObject(checkNotNull(request.body)).getJSONObject("answer").getString("id")

        private fun answer(status: Int, body: String = "") = ServiceAnswer(status, body.toByteArray())
    }

    private class PlayedSeal(private val opens: Boolean = true) : Seal {
        // Until when a file is being written.
        var written: CountDownLatch? = null

        override fun close(bytes: ByteArray): ByteArray {
            written?.await()
            return bytes
        }

        override fun open(closed: ByteArray) = if (opens) closed else throw IOException()
    }

    // The app of one process, as far as an account and its key go.
    private inner class App(
        server: Server,
        scope: CoroutineScope,
        google: PlayedGoogle,
        root: File = folder.root,
        longestHope: Duration = 1.minutes,
        beforeAnotherTry: Duration = 1.minutes,
        val seal: PlayedSeal = PlayedSeal(),
    ) {
        val told = mutableListOf<AppEvent>()
        private val phone = phoneDevice(root)
        val vault = SessionVault({ File(root, "sessions") }, seal) { if (it != VaultFault.Shut) throw AssertionError(it.word) }
        val account: AccountKeeper = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), told::add, { key.look() }, scope)
        val signIn = SignInKeeper(
            AccountDoors(server) { },
            account,
            UpdateKeeper(phone, NoTraining(), { }, scope),
            ArrivalKeeper(StoredArrival(phone), { }, scope),
            { },
            scope,
        )
        val driver = Driver(phone, server, vault::holding, { }, scope)
        val key: RestoreKeyKeeper = RestoreKeyKeeper(phone, google, vault, ServiceCalls(server, told::add), told::add, signIn, scope, longestHope, beforeAnotherTry)

        suspend fun isSignedIn() = account.person?.isPaused == false && sessions() == listOf("John Doe")

        suspend fun starts() = account.resume()

        suspend fun signsIn() = assertTrue(account.signIn(OpenedSession("John Doe", Credential("session of John Doe"), "John", "john@example.com")))

        suspend fun signsOut(scope: CoroutineScope) {
            val asks = scope.async { account.askToLeave("John Doe") }
            until { account.progress is AccountProgress.AsksToLeave }
            account.answer(LeaveAnswer.DISCARD)
            asks.await()
        }

        // The phone's file says so too by then.
        suspend fun keepsKey() = until { told.lastOrNull() is AppEvent.RestoreKeyKept }

        suspend fun sessions() = vault.sessions()?.map(Session::account)

        fun signIns() = told.filterIsInstance<AppEvent.AuthSignedIn>().map { it.door to it.outcome }
    }

    private suspend fun until(isSo: suspend () -> Boolean) = withTimeout(20_000) {
        while (!isSo()) {
            // As a screen does, with every frame.
            Snapshot.sendApplyNotifications()
            delay(20)
        }
    }

    private fun played(test: suspend CoroutineScope.(Server) -> Unit) = runBlocking {
        withTimeout(2.minutes) {
            ServicesOnLoopback(emptyList()).use { services -> test(Server(services.origin)) }
            coroutineContext.job.cancelChildren()
        }
    }

    // The app is over on the phone, and what Android copies of it stands on another one.
    private suspend fun CoroutineScope.newPhone(): File {
        coroutineContext.job.children.forEach { it.cancelAndJoin() }

        val copied = folder.newFolder()
        File(folder.root, "backed_up/stores").copyRecursively(File(copied, "backed_up/stores"))
        return copied
    }

    @Test
    fun `a phone keeps a key for whoever signs in, and their next phone opens signed in by it`() = played { server ->
        val google = PlayedGoogle()
        val old = App(server, this, google)
        old.starts()
        old.signsIn()
        until { old.told.lastOrNull() == AppEvent.RestoreKeyKept(isInCloud = true) }
        assertEquals(listOf("make"), google.asked)

        val carried = PlayedGoogle(google.key, isInCloud = false)
        val new = App(server, this, carried, newPhone())
        new.starts()
        assertEquals(false to true, new.isSignedIn() to new.key.mayOpen)
        until { new.told.lastOrNull() == AppEvent.RestoreKeyKept(isInCloud = false) }
        assertEquals(true to false, new.isSignedIn() to new.key.mayOpen)
        assertEquals(listOf("John Doe"), new.sessions())
        assertEquals(listOf(SignInDoor.RESTORE_KEY to SignInOutcome.OK), new.signIns())

        // Its own key takes the place of the one that came along.
        assertEquals(listOf("sign", "sign", "make"), carried.asked)
        assertEquals(emptyList<String>(), server.ended)
    }

    @Test
    fun `whoever has begun to sign in goes on, and the key opens the account once they turn back`() = played { server ->
        val google = PlayedGoogle()
        val old = App(server, this, google)
        old.starts()
        old.signsIn()
        old.keepsKey()

        val carried = PlayedGoogle(google.key).apply { ends = CompletableDeferred() }
        val new = App(server, this, carried, newPhone())
        new.starts()
        until { carried.asked == listOf("sign") }
        val turns = mutableListOf<OfferTurn>()
        new.signIn.standOn(Page.You)
        new.signIn.offer(SignInOffer.Again, turns::add)
        carried.ends?.complete(Unit)
        until { server.isAnyoneLetIn }

        // From the sheet to the page on which they type their address, and back.
        delay(300)
        assertEquals(false to true, new.isSignedIn() to new.signIn.isOffering)
        new.signIn.standOn(Page.EmailAddress)
        new.signIn.lowerOffer()
        Snapshot.sendApplyNotifications()
        delay(300)
        assertEquals(false, new.isSignedIn())

        new.signIn.standOn(Page.You)
        until { new.isSignedIn() }
        assertEquals(emptyList<OfferTurn>(), turns)
        assertEquals(null, new.signIn.reached)
        assertEquals(emptyList<String>(), server.ended)
    }

    @Test
    fun `whoever begins to sign in while the key opens the account is done as it is open`() = played { server ->
        val google = PlayedGoogle()
        val old = App(server, this, google)
        old.starts()
        old.signsIn()
        old.keepsKey()

        val new = App(server, this, PlayedGoogle(google.key), newPhone())
        val written = CountDownLatch(1)
        new.seal.written = written
        new.starts()
        until { server.isAnyoneLetIn }
        delay(300)
        val turns = mutableListOf<OfferTurn>()
        new.signIn.offer(SignInOffer.Again, turns::add)
        written.countDown()

        until { !new.signIn.isOffering }
        assertTrue(new.isSignedIn())
        assertEquals(listOf(OfferTurn.SignedIn), turns)
    }

    @Test
    fun `a key that cannot answer yet is asked again as its person comes back, and lets them in then`() = played { server ->
        val google = PlayedGoogle()
        val old = App(server, this, google)
        old.starts()
        old.signsIn()
        old.keepsKey()

        val carried = PlayedGoogle(google.key).apply { isReady = false }
        val new = App(server, this, carried, newPhone())
        new.key.askAgain()
        new.starts()
        until { !new.key.mayOpen }
        assertEquals(listOf(SignInDoor.RESTORE_KEY to SignInOutcome.NOT_YET), new.signIns())
        new.key.askAgain()
        until { carried.asked == listOf("sign", "sign") }

        carried.isReady = true
        new.key.askAgain()
        until { new.isSignedIn() }
        new.keepsKey()
        assertEquals(listOf(SignInDoor.RESTORE_KEY to SignInOutcome.NOT_YET, SignInDoor.RESTORE_KEY to SignInOutcome.OK), new.signIns())

        // It is asked for nobody who is signed in.
        new.key.askAgain()
        delay(300)
        assertEquals(listOf("sign", "sign", "sign", "sign", "make"), carried.asked)
        assertEquals(emptyList<AppEvent>(), new.told.filterIsInstance<AppEvent.ApiRequestFailed>())
    }

    @Test
    fun `whoever stays where they are is let in a while later by itself, which is tried once`() = played { server ->
        val google = PlayedGoogle()
        val old = App(server, this, google)
        old.starts()
        old.signsIn()
        old.keepsKey()
        val copied = newPhone()

        val late = PlayedGoogle(google.key).apply { isReady = false }
        val waiting = App(server, this, late, copied, beforeAnotherTry = 200.milliseconds)
        waiting.starts()
        until { late.asked.size == 2 }
        delay(600)
        assertEquals(2, late.asked.size)

        // A phone to which no key came says nothing of it.
        val none = PlayedGoogle()
        val without = App(server, this, none, copied, beforeAnotherTry = 200.milliseconds)
        without.starts()
        until { none.asked.size == 2 }
        assertEquals(emptyList<AppEvent>(), without.told.filterIsInstance<AppEvent.AuthSignedIn>())

        none.key = google.key
        without.key.askAgain()
        until { without.isSignedIn() }
    }

    @Test
    fun `whoever is quicker by hand stays, and the session that the key opened is ended`() = played { server ->
        val google = PlayedGoogle()
        val old = App(server, this, google)
        old.starts()
        old.signsIn()
        old.keepsKey()

        server.session = "a second session"
        val carried = PlayedGoogle(google.key).apply { ends = CompletableDeferred() }
        val new = App(server, this, carried, newPhone(), longestHope = 300.milliseconds)
        new.starts()
        until { carried.asked == listOf("sign") }

        // The key has its time and no more.
        until { !new.key.mayOpen }
        new.signsIn()
        assertTrue(new.isSignedIn())
        assertEquals(listOf("sign"), carried.asked)

        carried.ends?.complete(Unit)
        until { server.ended == listOf("a second session") }
        new.keepsKey()
        assertEquals(listOf("sign", "sign", "make"), carried.asked)
        assertTrue(new.isSignedIn())
        assertEquals(listOf(SignInDoor.RESTORE_KEY to SignInOutcome.NOT_YET, SignInDoor.EMAIL to SignInOutcome.OK), new.signIns())
    }

    @Test
    fun `whoever signs in by hand in the moment that the key opens the account stays by hand`() = played { server ->
        val google = PlayedGoogle()
        val old = App(server, this, google)
        old.starts()
        old.signsIn()
        old.keepsKey()

        server.session = "a second session"
        val carried = PlayedGoogle(google.key).apply { ends = CompletableDeferred() }
        val new = App(server, this, carried, newPhone())
        new.starts()
        until { carried.asked == listOf("sign") }

        // Both wait for a file that is being written, the key first.
        val written = CountDownLatch(1)
        new.seal.written = written
        launch { new.vault.forgetAttempt() }
        carried.ends?.complete(Unit)
        until { server.isAnyoneLetIn }
        delay(300)
        val byHand = async { new.signsIn() }
        delay(300)
        written.countDown()
        byHand.await()

        // The other session is ended as the person or the network comes back.
        assertTrue(new.isSignedIn())
        assertEquals("session of John Doe", (new.vault.holding("John Doe") as Holding.Kept).credential.token)
        assertEquals(listOf("a second session"), new.vault.ended().map(Credential::token))
    }

    // The page stands at once with what the copy brought.
    @Test
    @OptIn(ExperimentalTestApi::class)
    fun `nobody is told to sign in again while the key from the last phone may let them in`() {
        ServicesOnLoopback(emptyList()).use { services ->
            val server = Server(services.origin)
            val google = PlayedGoogle()
            val copied = runBlocking {
                val old = App(server, this, google)
                old.starts()
                old.signsIn()
                old.keepsKey()
                newPhone()
            }

            runEmptyComposeUiTest {
                val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
                val carried = PlayedGoogle(google.key).apply { ends = CompletableDeferred() }
                val app = App(server, scope, carried, copied)
                scope.launch { app.starts() }
                app.driver.start()
                app.driver.hear(Heard.InFront)
                val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
                activity.get().setContent {
                    Windmill(Pages(Page.InRoom(Room.Journal)), remembersNothing(), { menu -> menu() }, { }, { }, signIn = app.signIn, restoreKey = app.key)
                }
                waitUntilSo { carried.asked == listOf("sign") }

                // A store finds that it has no session as it first asks its service for something.
                tap("Journal")
                waitUntilSo {
                    scope.launch { app.account.look() }
                    app.account.person?.isPaused == true
                }
                waitForIdle()
                assertEquals(listOf(true, false), listOf(shows("You"), shows("Syncing paused")))

                carried.isReady = false
                carried.ends?.complete(Unit)
                waitUntilSo { shows("Syncing paused") }

                // A late key opens the account all the same, under a menu that stands.
                carried.isReady = true
                app.key.askAgain()
                waitUntilSo { !shows("Syncing paused") }

                // The sign-in is told of a moment after the pause is over.
                waitUntilSo { app.signIns().size == 2 }
                assertEquals(listOf(SignInDoor.RESTORE_KEY to SignInOutcome.NOT_YET, SignInDoor.RESTORE_KEY to SignInOutcome.OK), app.signIns())
                scope.cancel()
                activity.close()
            }
        }
    }

    @Test
    fun `a key that is still let go of is gone before its person's new one is made`() = played { server ->
        val google = PlayedGoogle()
        val app = App(server, this, google)
        app.starts()
        app.signsIn()
        app.keepsKey()

        google.ends = CompletableDeferred()
        app.signsOut(this)
        until { google.asked == listOf("make", "forget") }
        until { server.ended == listOf("session of John Doe") }
        app.signsIn()
        assertTrue(app.isSignedIn())
        delay(300)
        assertEquals(listOf("make", "forget"), google.asked)

        google.ends?.complete(Unit)
        until { server.opens == listOf("key 2") }
        assertEquals(listOf("make", "forget", "make"), google.asked)
        assertEquals("key 2", google.key?.id)
    }

    @Test
    fun `a key that is ready after its person has left is kept nowhere, and let go of`() = played { server ->
        val google = PlayedGoogle().apply { ends = CompletableDeferred() }
        val app = App(server, this, google)
        app.starts()
        app.signsIn()
        until { google.asked == listOf("make") }

        app.signsOut(this)
        assertEquals(Whose.Phones, app.account.whose)
        assertEquals(listOf("make"), google.asked)

        google.ends?.complete(Unit)
        until { google.asked == listOf("make", "forget") }
        until { google.key == null }
        assertEquals(emptyList<String>(), server.opens)
    }

    @Test
    fun `a phone without Google's services signs in and out as any other, and is never told of a key`() = played { server ->
        val google = PlayedGoogle().apply { isThere = false }
        val app = App(server, this, google)
        app.starts()
        app.signsIn()
        until { google.asked == listOf("make") }

        app.signsOut(this)
        until { google.asked == listOf("make", "forget") }
        assertEquals(emptyList<String>(), server.opens)
        assertEquals(listOf(SignInDoor.EMAIL to SignInOutcome.OK), app.signIns())
        assertEquals(emptyList<AppEvent>(), app.told.filterIsInstance<AppEvent.ApiRequestFailed>())
    }

    @Test
    fun `a key that found no service is made again as the network comes back, and one that was turned away waits for a start`() = played { server ->
        val google = PlayedGoogle()
        val app = App(server, this, google)
        app.starts()
        app.signsIn()
        app.keepsKey()

        val next = App(server, this, google)
        next.starts()
        until { next.isSignedIn() }
        next.key.hearNetworkBack()
        delay(300)
        assertEquals(listOf("make"), google.asked)

        server.hasDoors = false
        next.signsIn()
        until { google.asked.size == 2 }
        until { next.told.lastOrNull() is AppEvent.ApiRequestFailed }
        next.key.hearNetworkBack()
        delay(300)
        assertEquals(listOf("make", "make"), google.asked)

        server.isThere = false
        next.key.look()
        until { google.asked.size == 3 }
        until { next.told.count { it is AppEvent.ApiRequestFailed } == 2 }
        server.isThere = true
        next.key.hearNetworkBack()
        until { google.asked.size == 4 }
        until { next.told.count { it is AppEvent.ApiRequestFailed } == 3 }
        next.key.hearNetworkBack()
        delay(300)
        assertEquals(4, google.asked.size)

        server.hasDoors = true
        next.key.look()
        until { server.opens == listOf("key 5") }
    }

    @Test
    fun `a network that comes back while a key is on its way has it made again once that has failed, and only once`() = played { server ->
        server.isThere = false
        server.arrives = CompletableDeferred()
        val google = PlayedGoogle()
        val app = App(server, this, google)
        app.starts()
        app.signsIn()
        until { server.isOnItsWay }

        app.key.hearNetworkBack()
        delay(300)
        assertEquals(listOf("make"), google.asked)

        server.arrives?.complete(Unit)
        until { google.asked.size == 2 }
        delay(300)
        assertEquals(listOf("make", "make"), google.asked)

        // A phone may tell of two networks at once.
        app.key.hearNetworkBack()
        app.key.hearNetworkBack()
        until { google.asked.size == 3 }
        delay(300)
        assertEquals(listOf("make", "make", "make"), google.asked)

        server.isThere = true
        app.key.hearNetworkBack()
        app.keepsKey()
        assertEquals(listOf("key 4"), server.opens)
    }

    @Test
    fun `a network that comes back while a key is on its way asks for no other one where the service answers`() = played { server ->
        server.hasDoors = false
        server.arrives = CompletableDeferred()
        val google = PlayedGoogle()
        val app = App(server, this, google)
        app.starts()
        app.signsIn()
        until { server.isOnItsWay }

        app.key.hearNetworkBack()
        server.arrives?.complete(Unit)
        until { app.told.lastOrNull() is AppEvent.ApiRequestFailed }
        delay(300)
        assertEquals(listOf("make"), google.asked)

        server.hasDoors = true
        server.arrives = CompletableDeferred()
        app.key.look()
        until { server.isOnItsWay }
        app.key.hearNetworkBack()
        server.arrives?.complete(Unit)
        app.keepsKey()
        delay(300)
        assertEquals(listOf("make", "make"), google.asked)
        assertEquals(listOf("key 2"), server.opens)
    }

    @Test
    fun `a key that is not let go of is let go of the next time, and then no more`() = played { server ->
        val google = PlayedGoogle()
        val app = App(server, this, google)
        app.starts()
        app.signsIn()
        app.keepsKey()

        google.letsGo = false
        app.signsOut(this)
        until { google.asked == listOf("make", "forget") }
        google.letsGo = true
        app.key.look()
        until { google.key == null }

        app.key.look()
        delay(300)
        assertEquals(listOf("make", "forget", "forget"), google.asked)
    }

    // Such a phone looks as if its person had left.
    @Test
    fun `a phone that cannot read whose sessions it keeps leaves its key alone`() = played { server ->
        val google = PlayedGoogle()
        val app = App(server, this, google)
        app.starts()
        app.signsIn()
        app.keepsKey()

        val next = App(server, this, google, seal = PlayedSeal(opens = false))
        next.key.look()
        until { !next.key.mayOpen }
        delay(300)
        assertEquals(listOf("make"), google.asked)
    }
}
