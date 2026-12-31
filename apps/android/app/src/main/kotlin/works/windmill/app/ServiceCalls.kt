package works.windmill.app

import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.core.ApiFailure
import works.windmill.core.AppEvent
import works.windmill.core.CallMethod
import works.windmill.core.DoorCall
import works.windmill.system.Credential
import works.windmill.system.Method
import works.windmill.system.Network
import works.windmill.system.ServiceRequest

// Carries the calls that the library makes to the doors of our services, and hands it their answers to read.
class ServiceCalls(
    private val network: Network,
    private val tell: (AppEvent) -> Unit,
    private val longestWait: Duration = 15.seconds,
    private val longestAnswer: Long = 64L * 1024,
) {
    // What the library finds wrong with the answer is told.
    suspend fun <Read> carry(call: DoorCall, session: Credential?, read: suspend (UShort?, ByteArray) -> Pair<Read, ApiFailure?>): Read {
        val method = when (call.method()) {
            CallMethod.GET -> Method.GET
            CallMethod.POST -> Method.POST
            CallMethod.PUT -> Method.PUT
            CallMethod.DELETE -> Method.DELETE
        }
        val request = ServiceRequest(call.path(), headers = emptyMap(), session, call.body(), longestAnswer, method)
        val began = TimeSource.Monotonic.markNow()
        val answer = withTimeoutOrNull(longestWait) { network.send(request) }
        val took = began.elapsedNow().inWholeMilliseconds.toUInt()

        val status = answer?.status?.toUShort()
        val (said, failure) = read(status, answer?.body ?: ByteArray(0))
        failure?.let { tell(AppEvent.ApiRequestFailed(call.operation(), it, status, took)) }
        return said
    }
}
