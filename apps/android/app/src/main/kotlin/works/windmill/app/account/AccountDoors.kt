package works.windmill.app.account

import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.Session

// Why a door did not open. The server's own sentence is English alone, so the app has the words.
enum class DoorRefusal { UnfinishedAddress, TooManyCodes, WrongCode, NewerAppAlone, NoAnswer }

sealed interface CodeRequest {
    data object Sent : CodeRequest

    data class Refused(val why: DoorRefusal) : CodeRequest
}

sealed interface CodeAnswer {
    class SignedIn(val session: Session) : CodeAnswer

    data class Refused(val why: DoorRefusal) : CodeAnswer
}

// The account's own doors at the server: a code by email, and the end of a session.
class AccountDoors(private val network: Network) {
    suspend fun requestCode(email: String): CodeRequest {
        val answer = post("/v1/auth/magic-link", FORM.encodeToString(MailedCode(email, door = "app")))

        return when (answer?.status) {
            200 -> CodeRequest.Sent
            400 -> CodeRequest.Refused(DoorRefusal.UnfinishedAddress)
            429 -> CodeRequest.Refused(DoorRefusal.TooManyCodes)
            426 -> CodeRequest.Refused(DoorRefusal.NewerAppAlone)
            else -> CodeRequest.Refused(DoorRefusal.NoAnswer)
        }
    }

    suspend fun verifyCode(email: String, code: String): CodeAnswer {
        val answer = post("/v1/auth/verify-code", FORM.encodeToString(TypedCode(email, code, sessionTransport = "bearer")))

        return when (answer?.status) {
            200 -> session(answer)?.let(CodeAnswer::SignedIn) ?: CodeAnswer.Refused(DoorRefusal.NoAnswer)
            400, 410 -> CodeAnswer.Refused(DoorRefusal.WrongCode)
            429 -> CodeAnswer.Refused(DoorRefusal.TooManyCodes)
            426 -> CodeAnswer.Refused(DoorRefusal.NewerAppAlone)
            else -> CodeAnswer.Refused(DoorRefusal.NoAnswer)
        }
    }

    // Whether the server holds no such session any more.
    suspend fun end(session: Credential): Boolean {
        val answer = post("/v1/auth/logout", body = "", credential = session)

        return answer?.status == 204 || answer?.status == 401
    }

    private suspend fun post(path: String, body: String, credential: Credential? = null): ServiceAnswer? =
        withTimeoutOrNull(LONGEST_WAIT) {
            network.send(ServiceRequest(path, headers = emptyMap(), credential, body, LONGEST_ANSWER))
        }

    // None where a page of the network's stands in the server's place.
    private fun session(answer: ServiceAnswer): Session? {
        val opened = try {
            FORM.decodeFromString<OpenedSession>(answer.body.decodeToString())
        } catch (_: SerializationException) {
            return null
        }
        if (opened.user.id.isEmpty() || opened.token.isEmpty()) return null

        return Session(opened.user.id, Credential(opened.token), opened.user.name.orEmpty(), opened.user.email.orEmpty())
    }

    @Serializable
    private class MailedCode(val email: String, val door: String)

    @Serializable
    private class TypedCode(val email: String, val code: String, val sessionTransport: String)

    @Serializable
    private class OpenedSession(val user: Person, @SerialName("session") val token: String)

    @Serializable
    private class Person(val id: String, val name: String? = null, val email: String? = null)

    private companion object {
        val FORM = Json { ignoreUnknownKeys = true }
        val LONGEST_WAIT = 15.seconds
        const val LONGEST_ANSWER = 64L * 1024
    }
}
