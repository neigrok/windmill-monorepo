package works.windmill.app.account

import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONException
import org.json.JSONObject
import works.windmill.core.AccountDoorCall
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.AppleWalk
import works.windmill.core.CallMethod
import works.windmill.core.DoorSession
import works.windmill.core.GoogleDoor
import works.windmill.core.GoogleEnd
import works.windmill.core.GoogleNext
import works.windmill.core.GoogleWish
import works.windmill.core.NoStatement
import works.windmill.core.PlanCharge
import works.windmill.core.Provider
import works.windmill.core.ProviderRefusal
import works.windmill.core.SignInDoor
import works.windmill.core.SignInMethods
import works.windmill.core.SignInOutcome
import works.windmill.core.hearAnswerReport
import works.windmill.core.hearMethodRemoval
import works.windmill.core.hearSignInMethods
import works.windmill.core.hearSubscription
import works.windmill.system.Credential
import works.windmill.system.GoogleAnswer
import works.windmill.system.Method
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest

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

// A session that one of the doors opened, with the name and the address its person is shown by.
class OpenedSession(val account: String, val credential: Credential, val name: String, val email: String) {
    constructor(opened: DoorSession) : this(opened.account(), Credential(opened.credential()), opened.name(), opened.email())
}

sealed interface CodeAnswer {
    class SignedIn(val session: OpenedSession) : CodeAnswer

    data class Refused(val why: DoorRefusal) : CodeAnswer
}

// The account's own doors at the server: a code by email, the providers that open it too, and the end of a session.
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
        tell(AppEvent.AuthSignInStarted(SignInDoor.EMAIL))
        val answer = post(ApiOperation.VERIFY_CODE, "/v1/auth/verify-code", typed.toString())

        val told = when (answer?.status) {
            200 -> session(answer)?.let(CodeAnswer::SignedIn) ?: CodeAnswer.Refused(DoorRefusal.NotNow)
            400, 410 -> CodeAnswer.Refused(DoorRefusal.WrongCode)
            429 -> CodeAnswer.Refused(DoorRefusal.TooManyCodes)
            426 -> CodeAnswer.Refused(DoorRefusal.NewerAppAlone)
            null -> CodeAnswer.Refused(DoorRefusal.NoAnswer)
            else -> CodeAnswer.Refused(DoorRefusal.NotNow)
        }
        if (told is CodeAnswer.Refused) tell(AppEvent.AuthSignedIn(SignInDoor.EMAIL, SignInOutcome.FAILED))
        return told
    }

    // Whether the server holds no such session any more.
    suspend fun end(session: Credential): Boolean {
        val answer = post(ApiOperation.LOGOUT, "/v1/auth/logout", body = "", credential = session)

        return answer?.status == 204 || answer?.status == 401
    }

    // How the account of the session is opened, and none where the server does not say.
    suspend fun methods(session: Credential): SignInMethods? = AccountDoorCall.readsMethods().use { call ->
        carry(call, session) { status, body -> hearSignInMethods(status, body).let { it.methods to it.failure } }
    }

    // Why the provider still opens the account, and none where it does no more.
    suspend fun remove(provider: Provider, session: Credential): ProviderRefusal? = AccountDoorCall.removes(provider).use { call ->
        carry(call, session) { status, _ -> hearMethodRemoval(status).let { it.refusal to it.failure } }
    }

    // What goes on being charged once the account of the session is deleted, and none where the server does not say.
    suspend fun plan(session: Credential): PlanCharge? = AccountDoorCall.readsSubscription().use { call ->
        carry(call, session) { status, body -> hearSubscription(status, body).let { heard -> heard.plan?.use { it.charge() } to heard.failure } }
    }

    // Why a report did not come through, and none where it did. It may go without a session.
    suspend fun report(call: AccountDoorCall, session: Credential?): ApiFailure? = carry(call, session) { status, _ ->
        hearAnswerReport(status).let { it to it }
    }

    // The way through Google's door, as the library leads it. With a session it adds the door to its account, and without one it opens a session.
    suspend fun google(session: Credential?, sheet: suspend (String) -> GoogleAnswer): GoogleEnd {
        val wish = if (session == null) GoogleWish.SIGN_IN else GoogleWish.ADD

        return GoogleDoor(wish).use { door ->
            var end: GoogleEnd? = null
            while (end == null) {
                when (val next = door.next()) {
                    is GoogleNext.Calls -> next.call.use { call ->
                        carry(call, session) { status, body -> Unit to door.hearCall(status, body) }
                    }
                    is GoogleNext.ShowsSheet -> when (val answer = sheet(next.nonce)) {
                        is GoogleAnswer.Statement -> door.hearStatement(answer.token)
                        GoogleAnswer.Closed -> door.hearNoStatement(NoStatement.CLOSED)
                        GoogleAnswer.NotOnPhone -> door.hearNoStatement(NoStatement.NOT_ON_PHONE)
                        GoogleAnswer.Failed -> door.hearNoStatement(NoStatement.FAILED)
                    }
                    is GoogleNext.Over -> end = next.end
                }
            }
            end
        }
    }

    // One call of the walk to Apple's page, which hears the answer.
    suspend fun apple(walk: AppleWalk, call: AccountDoorCall, session: Credential?) =
        carry(call, session) { status, body -> Unit to walk.hearCall(status, body) }

    // A call that the library makes and whose answer it reads. What it finds wrong with the answer is told.
    suspend fun <Read> carry(call: AccountDoorCall, session: Credential?, read: suspend (UShort?, ByteArray) -> Pair<Read, ApiFailure?>): Read {
        val method = when (call.method()) {
            CallMethod.GET -> Method.GET
            CallMethod.POST -> Method.POST
            CallMethod.DELETE -> Method.DELETE
        }
        val request = ServiceRequest(call.path(), headers = emptyMap(), session, call.body(), LONGEST_ANSWER, method)
        val began = TimeSource.Monotonic.markNow()
        val answer = withTimeoutOrNull(LONGEST_WAIT) { network.send(request) }
        val took = began.took()

        val status = answer?.status?.toUShort()
        val (said, failure) = read(status, answer?.body ?: ByteArray(0))
        failure?.let { tell(AppEvent.ApiRequestFailed(call.operation(), it, status, took)) }
        return said
    }

    private suspend fun post(operation: ApiOperation, path: String, body: String, credential: Credential? = null): ServiceAnswer? {
        val request = ServiceRequest(path, headers = emptyMap(), credential, body, LONGEST_ANSWER)
        val began = TimeSource.Monotonic.markNow()
        val answer = withTimeoutOrNull(LONGEST_WAIT) { network.send(request) }

        val status = answer?.status
        if (status == null || status !in 200..299) {
            val failure = if (status == null) ApiFailure.TRANSPORT else ApiFailure.HTTP
            tell(AppEvent.ApiRequestFailed(operation, failure, status?.toUShort(), began.took()))
        }
        return answer
    }

    private fun TimeSource.Monotonic.ValueTimeMark.took(): UInt = elapsedNow().inWholeMilliseconds.toUInt()

    // None where a page of the network's stands in the server's place.
    private fun session(answer: ServiceAnswer): OpenedSession? = try {
        val opened = JSONObject(answer.body.decodeToString())
        val user = opened.getJSONObject("user")
        val shown = { name: String -> if (user.isNull(name)) "" else user.getString(name) }

        OpenedSession(user.getString("id"), Credential(opened.getString("session")), shown("name"), shown("email"))
            .takeIf { it.account.isNotEmpty() && it.credential.token.isNotEmpty() }
    } catch (_: JSONException) {
        null
    }

    private companion object {
        val LONGEST_WAIT = 15.seconds
        const val LONGEST_ANSWER = 64L * 1024
    }
}
