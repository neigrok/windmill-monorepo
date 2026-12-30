package works.windmill.app.account

import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.AppEvent
import works.windmill.core.AppleMethod
import works.windmill.core.Provider
import works.windmill.core.SignInDoor
import works.windmill.core.SignInMethods
import works.windmill.core.SignInOutcome
import works.windmill.shell.MethodRefusal
import works.windmill.system.Credential
import works.windmill.system.GoogleAnswer
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.Session
import works.windmill.system.SessionVault

@RunWith(RobolectricTestRunner::class)
class SignInMethodsKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    // The account of John Doe, which Apple opens too. Google's door answers as the test says.
    private class Server : Network {
        val asked = mutableListOf<String>()
        var google: String? = null
        var hasApple = true
        var isThere = true

        // Until when the next answer of the account about itself stays out.
        var answersAt: Job? = null
        var statement = ServiceAnswer(200, """{"user":{"id":"John Doe"},"attached":true}""".toByteArray())

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            asked += "${request.method} ${request.path} by ${request.credential?.token}"
            if (!isThere) return null

            return when (request.path) {
                "/v1/me" -> {
                    val said = me()
                    answersAt.also { answersAt = null }?.join()
                    ServiceAnswer(200, said.toByteArray())
                }
                "/v1/auth/google/nonce" -> ServiceAnswer(201, """{"nonce":"first-nonce"}""".toByteArray())
                "/v1/auth/google/native" -> statement.also { if ("attached" in it.body.decodeToString()) google = "john@example.org" }
                "/v1/me/sign-in-methods/apple" -> ServiceAnswer(204, ByteArray(0)).also { hasApple = false }
                else -> null
            }
        }

        private fun me(): String {
            val email = """{"kind":"email","email":"john@example.com"}"""
            val apple = """{"kind":"apple","email":"john@example.net","relay":true}""".takeIf { hasApple }
            val google = google?.let { """{"kind":"google","email":"$it"}""" }
            return """{"id":"John Doe","signInMethods":[${listOfNotNull(email, google, apple).joinToString(",")}]}"""
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private inner class Page(scope: CoroutineScope, sheet: AnsweredSheet) {
        val server = Server()
        val told = mutableListOf<AppEvent>()
        var askedForNewerApp = 0
        val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val keeper = SignInMethodsKeeper(
            AccountDoors(server, told::add),
            vault,
            sheet,
            apple = null,
            onNewerAppAlone = { askedForNewerApp += 1 },
            told::add,
            scope,
        )

        suspend fun opens() {
            vault.keep(Session("John Doe", Credential("first-token"), "John", "john@example.com"))
            keeper.open("John Doe")
            until { keeper.methods != null }
            server.asked.clear()
        }

        suspend fun rests() = until { !keeper.isUnderWay }

        suspend fun until(isSo: () -> Boolean) = withTimeout(10_000) {
            while (!isSo()) delay(20)
        }

        fun signIns() = told.filter { it is AppEvent.AuthSignInStarted || it is AppEvent.AuthSignedIn }
    }

    private fun played(
        sheet: AnsweredSheet = AnsweredSheet { nonce -> GoogleAnswer.Statement("John Doe by $nonce") },
        test: suspend (Page) -> Unit,
    ) = runBlocking { test(Page(this, sheet)) }

    private val apple = AppleMethod("john@example.net", isHidden = true)

    @Test
    fun `Google is added and Apple removed for the account that is here, which says each time how it stands`() = played { page ->
        page.opens()
        assertEquals(SignInMethods("john@example.com", google = null, apple), page.keeper.methods)

        // The second tap finds the first under way.
        page.keeper.addGoogle()
        page.keeper.addGoogle()
        page.rests()
        assertEquals(SignInMethods("john@example.com", "john@example.org", apple), page.keeper.methods)
        page.keeper.askToRemove(Provider.APPLE)
        page.keeper.remove()
        page.rests()
        assertEquals(SignInMethods("john@example.com", "john@example.org", apple = null), page.keeper.methods)

        val asked = listOf(
            "POST /v1/auth/google/nonce by first-token",
            "POST /v1/auth/google/native by first-token",
            "GET /v1/me by first-token",
            "DELETE /v1/me/sign-in-methods/apple by first-token",
            "GET /v1/me by first-token",
        )
        assertEquals(asked, page.server.asked)
        val told = listOf(
            AppEvent.AuthSignInStarted(SignInDoor.GOOGLE),
            AppEvent.AuthSignedIn(SignInDoor.GOOGLE, SignInOutcome.LINKED),
        )
        assertEquals(told, page.told)
    }

    @Test
    fun `a session in place of an added door changes nobody, and leaves the credential as it was`() = played { page ->
        page.opens()
        val jane = """{"user":{"id":"Jane Doe","email":"jane@example.com","name":null},"session":"second-token","created":true}"""
        page.server.statement = ServiceAnswer(200, jane.toByteArray())

        page.keeper.addGoogle()
        page.rests()
        assertEquals(MethodRefusal.GoogleFailed, page.keeper.refusal)
        assertEquals("first-token", (page.vault.holding("John Doe") as Holding.Kept).credential.token)
        assertEquals(Holding.Nothing, page.vault.holding("Jane Doe"))
        assertEquals(AppEvent.AuthSignedIn(SignInDoor.GOOGLE, SignInOutcome.FAILED), page.signIns().last())
    }

    @Test
    fun `each refusal is said as what it is, and a Google account of another in a dialog alone`() = played { page ->
        page.opens()
        suspend fun refused(status: Int, body: String = ""): MethodRefusal? {
            page.server.statement = ServiceAnswer(status, body.toByteArray())
            page.keeper.addGoogle()
            page.rests()
            return page.keeper.refusal
        }

        assertEquals(MethodRefusal.GoogleFailed, refused(401, """{"code":"google-failed"}"""))
        assertEquals(MethodRefusal.SignInToAdd, refused(401, """{"code":"unauthenticated"}"""))
        assertEquals(MethodRefusal.NotNow, refused(503))
        assertEquals(0, page.askedForNewerApp)
        assertEquals(MethodRefusal.NewerAppAlone, refused(426))
        assertEquals(1, page.askedForNewerApp)

        assertNull(refused(409, """{"code":"identity-taken"}"""))
        assertEquals(Provider.GOOGLE, page.keeper.inUse)
        page.keeper.leaveInUse()
        assertEquals(null, page.keeper.inUse)
    }

    @Test
    fun `whoever closes Google's sheet is told nothing, and one that fails or cannot be shown is told as what it is`() {
        played(AnsweredSheet { GoogleAnswer.Closed }) { page ->
            page.opens()
            page.keeper.addGoogle()
            page.rests()
            assertNull(page.keeper.refusal)
            assertEquals(AppEvent.AuthSignedIn(SignInDoor.GOOGLE, SignInOutcome.CANCELLED), page.signIns().last())
        }

        played(AnsweredSheet { GoogleAnswer.Failed }) { page ->
            page.opens()
            page.keeper.addGoogle()
            page.rests()
            assertEquals(MethodRefusal.GoogleFailed, page.keeper.refusal)
        }

        played(AnsweredSheet { GoogleAnswer.NotOnPhone }) { page ->
            page.opens()
            page.keeper.addGoogle()
            page.rests()
            assertEquals(MethodRefusal.GoogleNeedsAccount, page.keeper.refusal)
        }
    }

    @Test
    fun `a question of the page goes with it, also one that comes after the page was left or for the next account`() {
        val chosen = List(3) { Job() }
        var sheets = 0
        val sheet = AnsweredSheet { nonce ->
            chosen[sheets++].join()
            GoogleAnswer.Statement("John Doe by $nonce")
        }

        played(sheet) { page ->
            page.opens()
            page.server.statement = ServiceAnswer(409, """{"code":"identity-taken"}""".toByteArray())
            page.keeper.askToRemove(Provider.APPLE)
            assertEquals(true, page.keeper.asks)
            page.keeper.leave()
            assertEquals(false, page.keeper.asks)

            val asks = chosen.mapIndexed { at, choice ->
                page.keeper.open("John Doe")
                page.keeper.addGoogle()
                page.until { sheets == at + 1 }
                if (at == 1) page.keeper.leave()
                if (at == 2) page.keeper.open("Jane Doe")
                choice.complete()
                page.rests()
                page.keeper.asks
            }
            assertEquals(listOf(true, false, false), asks)
        }
    }

    @Test
    fun `an answer that comes after a later one brings nothing back`() = played { page ->
        page.opens()
        val slow = Job()
        page.server.answersAt = slow
        page.keeper.open("John Doe")
        page.until { page.server.answersAt == null }

        page.keeper.askToRemove(Provider.APPLE)
        page.keeper.remove()
        page.rests()
        slow.complete()
        repeat(10) { yield() }
        assertEquals(SignInMethods("john@example.com", google = null, apple = null), page.keeper.methods)
    }

    @Test
    fun `what the account said stands while nobody answers, and nothing of it is shown to the next account`() = played { page ->
        page.opens()
        page.server.isThere = false
        page.keeper.askToRemove(Provider.APPLE)
        page.keeper.remove()
        page.rests()
        assertEquals(MethodRefusal.NoConnection, page.keeper.refusal)
        assertEquals(SignInMethods("john@example.com", google = null, apple), page.keeper.methods)

        page.keeper.open("Jane Doe")
        assertNull(page.keeper.methods)
        assertNull(page.keeper.refusal)
    }
}
