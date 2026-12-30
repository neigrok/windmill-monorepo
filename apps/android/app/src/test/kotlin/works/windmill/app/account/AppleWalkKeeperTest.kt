package works.windmill.app.account

import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.plus
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.app.phoneDevice
import works.windmill.core.AppEvent
import works.windmill.core.AppleEnd
import works.windmill.core.AppleWish
import works.windmill.core.ProviderRefusal
import works.windmill.core.SignInDoor
import works.windmill.core.SignInOutcome
import works.windmill.core.WalkHint
import works.windmill.system.BrowserWalk
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.Session
import works.windmill.system.SessionVault

@RunWith(RobolectricTestRunner::class)
class AppleWalkKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    // Apple named Jane Doe under this code. The service takes it once, and knows nobody by her yet.
    private class Server(private val onDisk: () -> String?) : Network {
        val code = "a".repeat(43)
        val asked = mutableListOf<String>()
        var isThere = true
        var stopsBefore: String? = null
        var stopsAfter: String? = null
        var answersAt: Job? = null
        private val spent = mutableSetOf<String>()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            val said = request.body?.takeIf(String::isNotEmpty)?.let(::JSONObject) ?: JSONObject()
            val isWritten = listOf("returnCode", "appleTicket").all { !said.has(it) || said.getString(it) in onDisk().orEmpty() }
            asked += "${request.path} by ${request.credential?.token}" + if (isWritten) "" else " before it was written"
            if (!isThere) return null
            if (stopsBefore == request.path) awaitCancellation()

            val answer = when (request.path) {
                "/v1/auth/apple/browser" -> when {
                    said.getString("returnCode") != code || !spent.add(code) -> refused(410, "apple-return-expired")
                    request.credential == null -> done("""{"appleTicket":"a-ticket","expiresAt":900000}""")
                    else -> done("""{"user":{"id":"John Doe"},"attached":true}""")
                }
                "/v1/auth/apple/create" -> done(
                    """{"user":{"id":"Jane Doe","name":"Jane","email":"jane@example.com"},"session":"janes-token","created":true}""",
                )
                "/v1/me" -> {
                    val apple = if (code in spent) """,{"kind":"apple","email":"john@example.net","relay":true}""" else ""
                    done("""{"signInMethods":[{"kind":"email","email":"john@example.com"}$apple]}""")
                }
                "/v1/auth/logout" -> ServiceAnswer(204, ByteArray(0))
                else -> throw AssertionError(request.path)
            }
            if (stopsAfter == request.path) awaitCancellation()
            answersAt?.join()
            return answer
        }

        private fun done(body: String) = ServiceAnswer(200, body.toByteArray())

        private fun refused(status: Int, code: String) = ServiceAnswer(status, """{"code":"$code"}""".toByteArray())

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private val file get() = File(folder.root, "sessions")

    private fun onDisk(): String? = file.takeIf(File::exists)?.readBytes()?.toString(Charsets.ISO_8859_1)

    // The app of one process.
    private inner class App(server: Server, private val life: CoroutineScope, override var account: String? = null) : Seat {
        val told = mutableListOf<AppEvent>()
        val opened = mutableListOf<String>()
        val signedIn = mutableListOf<String>()
        var askedForNewerApp = 0
        var stopsInBrowser = false
        var stopsInSignIn = false
        var isWriting = false
        var isWrittenAt: Job? = null
        var keepsSessions = true
        var isFull = false
        val faults = mutableListOf<String>()
        val settles = Job()
        override suspend fun untilSettled() = settles.join()
        val vault = SessionVault({ file }, NoSeal) { if (isFull) faults += it.word else throw AssertionError(it.word) }
        private val browser = BrowserWalk { path ->
            opened += path + if ("verifier" in onDisk().orEmpty()) "" else " before it was written"
            if (stopsInBrowser) awaitCancellation()
            true
        }
        val keeper = AppleWalkKeeper(
            phoneDevice(folder.root),
            AccountDoors(server, told::add),
            vault,
            browser,
            seat = this,
            signIn = {
                if (stopsInSignIn) awaitCancellation()
                isWriting = true
                isWrittenAt?.join()
                if (keepsSessions) vault.keep(it)
                signedIn += "${it.account} ${it.name} ${it.email}"
            },
            onNewerAppAlone = { askedForNewerApp += 1 },
            told::add,
            life,
        )

        suspend fun until(isSo: () -> Boolean) = withTimeout(30_000) {
            while (!isSo()) delay(20)
        }

        suspend fun stands(there: AppleStand) = until { keeper.stand == there && !keeper.isUnderWay }

        suspend fun dies() = checkNotNull(life.coroutineContext[Job]).cancelAndJoin()

        fun signIns() = told.filter { it is AppEvent.AuthSignInStarted || it is AppEvent.AuthSignedIn }
    }

    private fun link(code: String) = "https://windmill.works/signin/apple?code=$code"

    // Each app is a process of its own over the same file.
    private inner class Played(private val scope: CoroutineScope) {
        val server = Server(::onDisk)
        private val lives = mutableListOf<Job>()

        fun app(account: String? = null, isSettled: Boolean = true) = App(server, scope + Job().also(lives::add), account).apply { if (isSettled) settles.complete() }

        suspend fun end() = lives.forEach { it.cancelAndJoin() }
    }

    private fun played(test: suspend Played.() -> Unit) = runBlocking {
        Played(this).run {
            test()
            end()
        }
    }

    @Test
    fun `a new person comes back by the link, says that she is new, and is signed in`() = played {
        val phone = app()
        phone.keeper.press(AppleWish.KEEP_LOG)
        phone.stands(AppleStand.Away(null))

        phone.keeper.hear(link(server.code))
        phone.stands(AppleStand.AsksWhose(null))
        assertEquals(AppleWish.KEEP_LOG, phone.keeper.wish)

        phone.keeper.createAccount()
        phone.until { phone.signedIn.isNotEmpty() && !phone.keeper.isUnderWay }

        assertEquals(1, phone.opened.size)
        assertTrue(phone.opened.single().matches(Regex("/v1/auth/apple/browser/start\\?challenge=[0-9a-f]{64}")))
        assertEquals(listOf("/v1/auth/apple/browser by null", "/v1/auth/apple/create by null"), server.asked)
        assertEquals(listOf("Jane Doe Jane jane@example.com"), phone.signedIn)
        assertNull(phone.vault.attempt())
        assertNull(phone.keeper.stand)
        assertNull(phone.keeper.ended)
        // That it is whole is told where the account comes to rest.
        assertEquals(listOf<AppEvent>(AppEvent.AuthSignInStarted(SignInDoor.APPLE)), phone.signIns())
    }

    @Test
    fun `a process that dies with the browser opening leaves the attempt to the next, which the link starts`() = played {
        val dying = app()
        dying.stopsInBrowser = true
        dying.keeper.press(AppleWish.PICK_UP)
        dying.until { dying.opened.isNotEmpty() }
        dying.dies()

        val next = app()
        next.keeper.hear(link(server.code))
        next.stands(AppleStand.AsksWhose(null))

        assertEquals(AppleWish.PICK_UP, next.keeper.wish)
        assertEquals(emptyList<String>(), next.opened)
        assertTrue(dying.opened.single().endsWith("before it was written").not())
    }

    @Test
    fun `a process that dies before the code is out leaves the code to the next`() = played {
        server.stopsBefore = "/v1/auth/apple/browser"
        val dying = app()
        dying.keeper.press(AppleWish.PICK_UP)
        dying.stands(AppleStand.Away(null))
        dying.keeper.hear(link(server.code))
        dying.until { server.asked.isNotEmpty() }
        dying.dies()

        server.stopsBefore = null
        val next = app()
        next.keeper.resume()
        next.stands(AppleStand.AsksWhose(null))

        assertEquals(List(2) { "/v1/auth/apple/browser by null" }, server.asked)
    }

    @Test
    fun `where the answer to the code died with the process, a person continues with Apple again`() = played {
        server.stopsAfter = "/v1/auth/apple/browser"
        val dying = app()
        dying.keeper.press(AppleWish.PICK_UP)
        dying.stands(AppleStand.Away(null))
        dying.keeper.hear(link(server.code))
        dying.until { server.asked.isNotEmpty() }
        dying.dies()

        server.stopsAfter = null
        val next = app()
        next.keeper.resume()
        next.stands(AppleStand.Away(WalkHint.EXPIRED))
    }

    @Test
    fun `where the answer to a door that was added died with the process, the account says that it is there`() = played {
        server.stopsAfter = "/v1/auth/apple/browser"
        val dying = app("John Doe")
        dying.vault.keep(Session("John Doe", Credential("johns-token"), "John", "john@example.com"))
        dying.keeper.press(AppleWish.ADD)
        dying.stands(AppleStand.Away(null))
        dying.keeper.hear(link(server.code))
        dying.until { server.asked.isNotEmpty() }
        dying.dies()

        server.stopsAfter = null
        val next = app("John Doe")
        next.keeper.resume()
        next.until { next.keeper.ended != null }

        assertEquals(AppleWalkEnd(AppleWish.ADD, AppleEnd.Added), next.keeper.ended)
        val asked = listOf("/v1/auth/apple/browser", "/v1/auth/apple/browser", "/v1/me").map { "$it by johns-token" }
        assertEquals(asked, server.asked)
        assertNull(next.vault.attempt())
    }

    @Test
    fun `a process that dies at the question asks it again, and the credential takes the attempt's place`() = played {
        val dying = app()
        dying.keeper.press(AppleWish.KEEP_PAGES)
        dying.stands(AppleStand.Away(null))
        dying.keeper.hear(link(server.code))
        dying.stands(AppleStand.AsksWhose(null))
        dying.dies()

        val next = app()
        next.keeper.resume()
        next.stands(AppleStand.AsksWhose(null))
        next.keeper.createAccount()
        next.until { next.signedIn.isNotEmpty() }
        next.dies()

        val last = app("Jane Doe")
        last.keeper.resume()
        delay(300)
        assertNull(last.keeper.stand)
        assertEquals(listOf("Jane Doe"), last.vault.sessions()?.map(Session::account))
        assertEquals(1, server.asked.count { "browser" in it })
        assertTrue(server.asked.none { "before it was written" in it })
    }

    @Test
    fun `a process that dies as the person is signed in leaves the walk whole, and the next asks again`() = played {
        val dying = app()
        dying.stopsInSignIn = true
        dying.keeper.press(AppleWish.KEEP_LOG)
        dying.stands(AppleStand.Away(null))
        dying.keeper.hear(link(server.code))
        dying.stands(AppleStand.AsksWhose(null))
        dying.keeper.createAccount()
        dying.until { server.asked.last().startsWith("/v1/auth/apple/create") }
        delay(300)
        dying.dies()

        val next = app()
        next.keeper.resume()
        next.stands(AppleStand.AsksWhose(null))
    }

    @Test
    fun `where the session cannot be written down, the attempt that is spent goes all the same`() = played {
        val phone = app()
        phone.keepsSessions = false
        phone.keeper.press(AppleWish.PICK_UP)
        phone.stands(AppleStand.Away(null))
        phone.keeper.hear(link(server.code))
        phone.stands(AppleStand.AsksWhose(null))
        assertTrue("verifier" in onDisk().orEmpty())

        phone.keeper.createAccount()
        phone.until { phone.signedIn.isNotEmpty() && !phone.keeper.isUnderWay }
        assertFalse("verifier" in onDisk().orEmpty())
    }

    @Test
    fun `two presses in one moment are one walk, whose attempt is the one on the disk`() = played {
        val phone = app()
        phone.keeper.press(AppleWish.PICK_UP)
        phone.keeper.press(AppleWish.PICK_UP)
        phone.stands(AppleStand.Away(null))

        val verifier = JSONObject(checkNotNull(phone.vault.attempt()).text).getString("verifier")
        val challenge = MessageDigest.getInstance("SHA-256").digest(verifier.toByteArray()).joinToString("") { "%02x".format(it) }
        assertEquals(listOf("/v1/auth/apple/browser/start?challenge=$challenge"), phone.opened)
        assertEquals(listOf<AppEvent>(AppEvent.AuthSignInStarted(SignInDoor.APPLE)), phone.signIns())
    }

    @Test
    fun `no browser opens where the attempt cannot be written down`() = played {
        File(folder.root, "sessions.next").mkdirs()
        val phone = app()
        phone.isFull = true
        phone.keeper.press(AppleWish.PICK_UP)
        phone.until { phone.faults.isNotEmpty() && !phone.keeper.isUnderWay }

        assertEquals(emptyList<String>(), phone.opened)
        assertTrue(phone.keeper.stand is AppleStand.Rests || phone.keeper.ended != null)
    }

    @Test
    fun `a link that starts the app waits until it is known who is here, and is neither dropped nor taken for nobody's`() = played {
        val dying = app("John Doe")
        dying.vault.keep(Session("John Doe", Credential("johns-token"), "John", "john@example.com"))
        dying.keeper.press(AppleWish.ADD)
        dying.stands(AppleStand.Away(null))
        dying.dies()

        val next = app(isSettled = false)
        next.keeper.resume()
        next.keeper.hear(link(server.code))
        delay(300)
        assertEquals(emptyList<String>(), server.asked)
        assertTrue("verifier" in onDisk().orEmpty())

        next.account = "John Doe"
        next.settles.complete()
        next.until { next.keeper.ended != null }
        assertEquals(AppleWalkEnd(AppleWish.ADD, AppleEnd.Added), next.keeper.ended)
        assertEquals(listOf("/v1/auth/apple/browser by johns-token"), server.asked)
    }

    @Test
    fun `a link that is nobody's, or finds another account here, leads nowhere`() = played {
        val phone = app()
        phone.keeper.hear(link(server.code))
        delay(300)
        assertNull(phone.keeper.wish)

        phone.keeper.press(AppleWish.PICK_UP)
        phone.stands(AppleStand.Away(null))
        phone.dies()

        val another = app("John Doe")
        another.keeper.hear(link(server.code))
        another.until { "verifier" !in onDisk().orEmpty() }
        assertNull(another.keeper.wish)
        assertEquals(emptyList<String>(), server.asked)
    }

    @Test
    fun `whoever has no connection tries the same code again, and whoever adds asks with a credential or not at all`() = played {
        val phone = app("John Doe")
        phone.keeper.press(AppleWish.ADD)
        phone.stands(AppleStand.Away(null))

        // The credential is gone, and without it the service would take them for somebody new.
        phone.keeper.hear(link(server.code))
        phone.stands(AppleStand.Rests(ProviderRefusal.NO_ANSWER))
        assertEquals(emptyList<String>(), server.asked)

        phone.vault.keep(Session("John Doe", Credential("johns-token"), "John", "john@example.com"))
        server.isThere = false
        phone.keeper.press(AppleWish.ADD)
        phone.until { server.asked.size == 1 }
        phone.stands(AppleStand.Rests(ProviderRefusal.NO_ANSWER))

        server.isThere = true
        phone.keeper.press(AppleWish.ADD)
        phone.until { phone.keeper.ended == AppleWalkEnd(AppleWish.ADD, AppleEnd.Added) }
        assertEquals(List(2) { "/v1/auth/apple/browser by johns-token" }, server.asked)
        assertEquals(
            listOf(AppEvent.AuthSignInStarted(SignInDoor.APPLE), AppEvent.AuthSignedIn(SignInDoor.APPLE, SignInOutcome.LINKED)),
            phone.signIns(),
        )
    }

    @Test
    fun `whoever wants something else goes to Apple's page anew, and not on with the walk that rests`() = played {
        val phone = app()
        server.isThere = false
        phone.keeper.press(AppleWish.PICK_UP)
        phone.stands(AppleStand.Away(null))
        phone.keeper.hear(link(server.code))
        phone.stands(AppleStand.Rests(ProviderRefusal.NO_ANSWER))

        // Signed in by email meanwhile.
        server.isThere = true
        phone.vault.keep(Session("John Doe", Credential("johns-token"), "John", "john@example.com"))
        phone.account = "John Doe"
        phone.keeper.press(AppleWish.ADD)
        phone.stands(AppleStand.Away(null))
        assertEquals(AppleWish.ADD, phone.keeper.wish)
        assertEquals(2, phone.opened.distinct().size)

        phone.keeper.hear(link(server.code))
        phone.until { phone.keeper.ended == AppleWalkEnd(AppleWish.ADD, AppleEnd.Added) }
        assertEquals(listOf("/v1/auth/apple/browser by null", "/v1/auth/apple/browser by johns-token"), server.asked)
        assertEquals(emptyList<String>(), phone.signedIn)
    }

    @Test
    fun `whoever leaves while an account is made is not signed in by it, and its session is ended`() = played {
        val phone = app()
        phone.keeper.press(AppleWish.PICK_UP)
        phone.stands(AppleStand.Away(null))
        phone.keeper.hear(link(server.code))
        phone.stands(AppleStand.AsksWhose(null))

        val answers = Job()
        server.answersAt = answers
        phone.keeper.createAccount()
        phone.until { "create" in server.asked.last() }
        phone.keeper.leave()
        answers.complete()
        phone.until { server.asked.last() == "/v1/auth/logout by janes-token" }

        assertEquals(emptyList<String>(), phone.signedIn)
        assertNull(phone.vault.attempt())
        assertNull(phone.keeper.stand)
        assertEquals(AppEvent.AuthSignedIn(SignInDoor.APPLE, SignInOutcome.CANCELLED), phone.signIns().last())
    }

    @Test
    fun `whoever leaves while the session is written down is signed in by it, and is not counted as one who left`() = played {
        val phone = app()
        phone.keeper.press(AppleWish.PICK_UP)
        phone.stands(AppleStand.Away(null))
        phone.keeper.hear(link(server.code))
        phone.stands(AppleStand.AsksWhose(null))

        val written = Job()
        phone.isWrittenAt = written
        phone.keeper.createAccount()
        phone.until { phone.isWriting }
        phone.keeper.leave()
        assertTrue(phone.keeper.isUnderWay)
        written.complete()
        phone.until { !phone.keeper.isUnderWay }

        assertEquals(listOf("Jane Doe Jane jane@example.com"), phone.signedIn)
        assertNull(phone.vault.attempt())
        assertEquals(listOf<AppEvent>(AppEvent.AuthSignInStarted(SignInDoor.APPLE)), phone.signIns())
    }
}
