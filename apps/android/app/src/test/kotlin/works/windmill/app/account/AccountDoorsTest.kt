package works.windmill.app.account

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.AppEvent
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket

@RunWith(RobolectricTestRunner::class)
class AccountDoorsTest {
    // Answers everything alike, and keeps what it was asked.
    private class Server(private val status: Int?, private val body: String = "") : Network {
        val asked = mutableListOf<String>()

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            asked += "${request.path} ${request.body} by ${request.credential?.token}"
            return status?.let { ServiceAnswer(it, body.toByteArray()) }
        }
    }

    private fun said(answer: CodeAnswer): String = when (answer) {
        is CodeAnswer.SignedIn -> with(answer.session) { "$account $name $email ${credential.token}" }
        is CodeAnswer.Refused -> answer.why.name
    }

    private suspend fun typed(status: Int?, body: String = "") =
        said(AccountDoors(Server(status, body)) { }.verifyCode("john@example.com", "123456"))

    @Test
    fun `a code is asked for, typed, and opens a session that can be ended`() = runBlocking {
        val opened = """{"user":{"id":"John Doe","email":"john@example.com","name":null},"session":"first-token"}"""
        val server = Server(200, opened)
        val doors = AccountDoors(server) { }

        assertEquals(CodeRequest.Sent, doors.requestCode("john@example.com"))
        assertEquals("John Doe  john@example.com first-token", said(doors.verifyCode("john@example.com", "123456")))
        assertEquals(false, doors.end(Credential("first-token")))
        val asked = listOf(
            """/v1/auth/magic-link {"email":"john@example.com","door":"app"} by null""",
            """/v1/auth/verify-code {"email":"john@example.com","code":"123456","sessionTransport":"bearer"} by null""",
            "/v1/auth/logout  by first-token",
        )
        assertEquals(asked, server.asked)
    }

    @Test
    fun `each refusal has its kind, and what is no answer of the server's is none`() = runBlocking {
        val requested = listOf(400, 429, 426, 503, null).map { AccountDoors(Server(it)) { }.requestCode("john@example.com") }
        val refusals = listOf(
            DoorRefusal.UnfinishedAddress,
            DoorRefusal.TooManyCodes,
            DoorRefusal.NewerAppAlone,
            DoorRefusal.NotNow,
            DoorRefusal.NoAnswer,
        )
        assertEquals(refusals.map(CodeRequest::Refused), requested)

        val typed = listOf(410, 400, 429, 426, 503, null).map { typed(it) }
        assertEquals(listOf("WrongCode", "WrongCode", "TooManyCodes", "NewerAppAlone", "NotNow", "NoAnswer"), typed)
        val strange = listOf("<html>", "{}", """{"user":{"id":""},"session":"first-token"}""", """{"user":{"id":"John Doe"}}""")
        assertEquals(List(4) { "NotNow" }, strange.map { typed(200, it) })
    }

    @Test
    fun `each door tells what came of it, and never of whom`() = runBlocking {
        val told = mutableListOf<AppEvent>()
        val doors = AccountDoors(Server(429), told::add)
        doors.requestCode("john@example.com")
        doors.verifyCode("john@example.com", "123456")

        val names = told.map { if (it is AppEvent.ApiRequestFailed) "${it.operation} ${it.failure} ${it.status}" else it.toString() }
        val expected = listOf(
            "AuthCodeRequested",
            "REQUEST_CODE HTTP 429",
            "AuthCodeSent(isSent=false)",
            "AuthSignInStarted(door=EMAIL)",
            "VERIFY_CODE HTTP 429",
            "AuthSignedIn(door=EMAIL, outcome=FAILED)",
        )
        assertEquals(expected, names.map { it.substringAfterLast('$').substringBefore('@') })
    }

    @Test
    fun `a session is over where the server ended it or knows it no more`() = runBlocking {
        val over = listOf(204, 401, 500, null).map { AccountDoors(Server(it)) { }.end(Credential("first-token")) }
        assertEquals(listOf(true, true, false, false), over)
    }
}
