package works.windmill.app.account

import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONException
import org.json.JSONObject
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
        val answer = post("/v1/auth/magic-link", JSONObject().put("email", email).put("door", "app").toString())

        return when (answer?.status) {
            200 -> CodeRequest.Sent
            400 -> CodeRequest.Refused(DoorRefusal.UnfinishedAddress)
            429 -> CodeRequest.Refused(DoorRefusal.TooManyCodes)
            426 -> CodeRequest.Refused(DoorRefusal.NewerAppAlone)
            else -> CodeRequest.Refused(DoorRefusal.NoAnswer)
        }
    }

    suspend fun verifyCode(email: String, code: String): CodeAnswer {
        val typed = JSONObject().put("email", email).put("code", code).put("sessionTransport", "bearer")
        val answer = post("/v1/auth/verify-code", typed.toString())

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
    private fun session(answer: ServiceAnswer): Session? = try {
        val opened = JSONObject(answer.body.decodeToString())
        val user = opened.getJSONObject("user")
        val shown = { name: String -> if (user.isNull(name)) "" else user.getString(name) }

        Session(user.getString("id"), Credential(opened.getString("session")), shown("name"), shown("email"))
            .takeIf { it.account.isNotEmpty() && it.credential.token.isNotEmpty() }
    } catch (_: JSONException) {
        null
    }

    private companion object {
        val LONGEST_WAIT = 15.seconds
        const val LONGEST_ANSWER = 64L * 1024
    }
}
