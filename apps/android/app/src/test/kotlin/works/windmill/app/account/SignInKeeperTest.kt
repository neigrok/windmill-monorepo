package works.windmill.app.account

import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.app.ArrivalKeeper
import works.windmill.app.BrokenStores
import works.windmill.app.NoTraining
import works.windmill.app.Page
import works.windmill.app.StoredArrival
import works.windmill.app.UpdateKeeper
import works.windmill.app.phoneDevice
import works.windmill.shell.Room
import works.windmill.shell.SignInOffer
import works.windmill.shell.SignInRefusal
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.SessionVault

@RunWith(RobolectricTestRunner::class)
class SignInKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    // Answers for a code when the test says so. Nobody answers for anything else.
    private class Server : Network {
        val asked = mutableListOf<String>()
        private val answers = mutableListOf<CompletableDeferred<ServiceAnswer?>>()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (request.path !in listOf("/v1/auth/magic-link", "/v1/auth/verify-code")) return null

            val answer = CompletableDeferred<ServiceAnswer?>()
            asked += Regex("\"code\":\"(\\d+)\"").find(request.body.orEmpty())?.groupValues?.get(1) ?: request.path
            answers += answer

            return answer.await()
        }

        suspend fun answers(status: Int, body: String = "") =
            says(ServiceAnswer(status, body.encodeToByteArray()))

        suspend fun loses() = says(null)

        private suspend fun says(answer: ServiceAnswer?) {
            answers.removeFirst().complete(answer)
            repeat(10) { yield() }
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private suspend fun SignInKeeper.types(code: String) {
        typeCode("john@example.com", code)
        repeat(10) { yield() }
    }

    private suspend fun until(isSo: () -> Boolean) = withTimeout(10_000) {
        while (!isSo()) delay(20)
    }

    private fun played(test: suspend CoroutineScope.(Server, SignInKeeper) -> Unit) = runBlocking {
        val server = Server()
        val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val phone = phoneDevice(folder.root)
        val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, this), { }, { }, this)

        test(server, SignInKeeper(AccountDoors(server) { }, account, UpdateKeeper(phone, NoTraining(), { }, this), ArrivalKeeper(StoredArrival(phone), { }, this), { }, this))
        coroutineContext.job.cancelChildren()
    }

    @Test
    fun `whoever comes back from Apple is offered what they went there for`() =
        assertEquals(SignInOffer.entries, SignInOffer.entries.map { it.wish.offer })

    @Test
    fun `a refusal is of the code it came to, and is over with the first digit that changes`() = played { server, signIn ->
        signIn.types("654321")
        server.answers(410)
        assertEquals(SignInRefusal.WrongCode, signIn.refusal)

        signIn.types("65432")
        assertEquals(null, signIn.refusal)
        signIn.types("654321")
        server.answers(429)
        assertEquals(SignInRefusal.TooManyCodes, signIn.refusal)
        assertEquals(listOf("654321", "654321"), server.asked)
    }

    @Test
    fun `a code typed while another is checked is checked next, and what was said of the first is not told`() =
        played { server, signIn ->
            signIn.types("654321")
            signIn.types("111111")
            server.answers(410)
            assertEquals(null, signIn.refusal)
            assertEquals(true, signIn.isUnderWay)
            signIn.types("11111")
            server.answers(410)
            assertEquals(null, signIn.refusal)

            signIn.types("111111")

            server.answers(410)
            assertEquals(SignInRefusal.WrongCode, signIn.refusal)
            assertEquals(listOf("654321", "111111", "111111"), server.asked)
        }

    @Test
    fun `a phone that is turned while a code is checked or after it says what went wrong, and the page before never does`() = played { server, signIn ->
        val page = Page.EmailCode("john@example.com")
        signIn.types("654321")
        // The page that is drawn anew tells where the person is, and what stands in its field.
        suspend fun turns() {
            signIn.standOn(page)
            signIn.types("654321")
        }

        turns()
        server.answers(410)
        assertEquals(SignInRefusal.WrongCode, signIn.refusal)
        turns()
        assertEquals(SignInRefusal.WrongCode, signIn.refusal)
        assertEquals(listOf("654321"), server.asked)

        signIn.standOn(Page.EmailAddress)
        assertEquals(null, signIn.refusal)
        turns()
        signIn.standOn(Page.EmailAddress)
        server.answers(410)
        assertEquals(null, signIn.refusal)
        assertEquals(listOf("654321", "654321"), server.asked)
    }

    @Test
    fun `a code that signed somebody in is spent, whatever its page tells before it is gone`() = played { server, signIn ->
        signIn.types("654321")
        server.answers(200, """{"session":"session of John Doe","user":{"id":"John Doe","name":null,"email":null}}""")
        until { signIn.reached == Reached.End }

        signIn.standOn(Page.EmailCode("john@example.com"))
        signIn.types("654321")
        signIn.types("65432")
        signIn.types("111111")
        signIn.follow()
        signIn.types("111111")
        assertEquals(null, signIn.refusal)
        assertEquals(listOf("654321"), server.asked)
    }

    @Test
    fun `a code that had no connection is checked as the network comes back or Done is pressed, and a wrong one is not`() =
        played { server, signIn ->
            signIn.types("654321")
            server.loses()
            assertEquals(SignInRefusal.NoConnection, signIn.refusal)

            signIn.hearNetwork(isThere = false)
            assertEquals(false, signIn.isUnderWay)
            signIn.hearNetwork(isThere = true)
            repeat(10) { yield() }
            server.loses()
            signIn.checkAgain()
            repeat(10) { yield() }
            server.answers(410)
            assertEquals(SignInRefusal.WrongCode, signIn.refusal)

            signIn.hearNetwork(isThere = true)
            signIn.checkAgain()
            repeat(10) { yield() }
            assertEquals(listOf("654321", "654321", "654321"), server.asked)

            signIn.types("111111")
            server.answers(429)
            signIn.hearNetwork(isThere = true)
            assertEquals(SignInRefusal.TooManyCodes, signIn.refusal)
            assertEquals(false, signIn.isUnderWay)
        }

    @Test
    fun `whoever made an offer hears what comes of it, until it is declined or its person comes out on another page`() =
        played { server, signIn ->
            val opened = """{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"session of John Doe"}"""
            val heard = mutableListOf<OfferTurn>()
            val room = Page.InRoom(Room.Journal)
            suspend fun signsIn(code: String) {
                signIn.types(code)
                server.answers(200, opened)
                until { signIn.reached == Reached.End }
                signIn.follow()
            }

            signIn.standOn(room)
            signIn.offer(SignInOffer.KeepPages, heard::add)
            signIn.declineOffer()
            signIn.standOn(Page.You)
            assertEquals(listOf(OfferTurn.Declined), heard)

            heard.clear()
            signIn.standOn(room)
            signIn.offer(SignInOffer.Talk, heard::add)
            signIn.standOn(Page.EmailAddress)
            signIn.standOn(room)
            assertEquals(emptyList<OfferTurn>(), heard)
            signsIn("123456")
            signIn.standOn(room)
            assertEquals(listOf(OfferTurn.SignedIn), heard)
            signIn.standOn(Page.You)
            assertEquals(listOf(OfferTurn.SignedIn, OfferTurn.Strayed), heard)

            heard.clear()
            signIn.standOn(room)
            signIn.offer(SignInOffer.Again, heard::add)
            signIn.standOn(Page.EmailAddress)
            signIn.standOn(Page.You)
            signsIn("654321")
            assertEquals(listOf(OfferTurn.Strayed), heard)
        }

    @Test
    fun `whoever left the page they asked from is not led to the code, though they came to it again`() =
        played { server, signIn ->
            signIn.standOn(Page.EmailAddress)
            signIn.send("john@example.com")
            repeat(10) { yield() }
            signIn.standOn(Page.You)
            signIn.standOn(Page.EmailAddress)
            server.answers(200)
            assertEquals(null, signIn.reached)

            signIn.send("jane@example.com")
            repeat(10) { yield() }
            signIn.standOn(Page.You)
            server.answers(429)
            assertEquals(null, signIn.refusal)

            repeat(2) { signIn.send("jane@example.com") }
            repeat(10) { yield() }
            server.answers(200)
            assertEquals(Reached.Code("jane@example.com"), signIn.reached)
            assertEquals(30, signIn.resendsIn)
            assertEquals(List(3) { "/v1/auth/magic-link" }, server.asked)
        }

    @Test
    fun `another code that could not be sent is said to be so though the field was emptied for it`() =
        played { server, signIn ->
            signIn.types("654321")
            server.answers(410)
            signIn.sendAgain("john@example.com")
            repeat(10) { yield() }
            server.answers(429)
            signIn.types("")
            assertEquals(SignInRefusal.TooManyCodes, signIn.refusal)
            assertEquals(listOf("654321", "/v1/auth/magic-link"), server.asked)
        }
}
