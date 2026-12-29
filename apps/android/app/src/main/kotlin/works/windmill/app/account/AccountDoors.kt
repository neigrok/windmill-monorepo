package works.windmill.app.account

import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONException
import org.json.JSONObject
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.SignInOutcome
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.Session

// Why a door did not open. The server's own sentence is English alone, so the app has the words.
enum class DoorRefusal {
    UnfinishedAddress,
    TooManyCodes,
    WrongCode,
    NewerAppAlone,

    // The server was reached, and cannot do it now.
    NotNow,

    // Nothing came back.
    NoAnswer,
}

sealed interface CodeRequest {
    data object Sent : CodeRequest

    data class Refused(val why: DoorRefusal) : CodeRequest
}

sealed interface CodeAnswer {
    class SignedIn(val session: Session) : CodeAnswer

    data class Refused(val why: DoorRefusal) : CodeAnswer
}

// The account's own doors at the server: a code by email, and the end of a session.
class AccountDoors(private val network: Network, private val tell: (AppEvent) -> Unit) {
    suspend fun requestCode(email: String): CodeRequest {
        tell(AppEvent.AuthCodeRequested)
        val answer = post(ApiOperation.REQUEST_CODE, "/v1/auth/magic-link", JSONObject().put("email", email).put("door", "app").toString())

        tell(AppEvent.AuthCodeSent(isSent = answer?.status == 200))

        return when (answer?.status) {
            200 -> CodeRequest.Sent
            400 -> CodeRequest.Refused(DoorRefusal.UnfinishedAddress)
            429 -> CodeRequest.Refused(DoorRefusal.TooManyCodes)
            426 -> CodeRequest.Refused(DoorRefusal.NewerAppAlone)
            null -> CodeRequest.Refused(DoorRefusal.NoAnswer)
            else -> CodeRequest.Refused(DoorRefusal.NotNow)
        }
    }

    suspend fun verifyCode(email: String, code: String): CodeAnswer {
        val typed = JSONObject().put("email", email).put("code", code).put("sessionTransport", "bearer")
        tell(AppEvent.AuthSignInStarted)
        val answer = post(ApiOperation.VERIFY_CODE, "/v1/auth/verify-code", typed.toString())

        val told = when (answer?.status) {
            200 -> session(answer)?.let(CodeAnswer::SignedIn) ?: CodeAnswer.Refused(DoorRefusal.NotNow)
            400, 410 -> CodeAnswer.Refused(DoorRefusal.WrongCode)
            429 -> CodeAnswer.Refused(DoorRefusal.TooManyCodes)
            426 -> CodeAnswer.Refused(DoorRefusal.NewerAppAlone)
            null -> CodeAnswer.Refused(DoorRefusal.NoAnswer)
            else -> CodeAnswer.Refused(DoorRefusal.NotNow)
        }
        if (told is CodeAnswer.Refused) tell(AppEvent.AuthSignedIn(SignInOutcome.FAILED))
        return told
    }

    // Whether the server holds no such session any more.
    suspend fun end(session: Credential): Boolean {
        val answer = post(ApiOperation.LOGOUT, "/v1/auth/logout", body = "", credential = session)

        return answer?.status == 204 || answer?.status == 401
    }

    private suspend fun post(operation: ApiOperation, path: String, body: String, credential: Credential? = null): ServiceAnswer? {
        val request = ServiceRequest(path, headers = emptyMap(), credential, body, LONGEST_ANSWER)
        val began = TimeSource.Monotonic.markNow()
        val answer = withTimeoutOrNull(LONGEST_WAIT) { network.send(request) }

        val status = answer?.status
        if (status == null || status !in 200..299) {
            val failure = if (status == null) ApiFailure.TRANSPORT else ApiFailure.HTTP
            val took = began.elapsedNow().inWholeMilliseconds.toUInt()
            tell(AppEvent.ApiRequestFailed(operation, failure, status?.toUShort(), took))
        }
        return answer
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
