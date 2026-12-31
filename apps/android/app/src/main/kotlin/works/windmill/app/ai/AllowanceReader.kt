package works.windmill.app.ai

import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.HeardAllowance
import works.windmill.core.allowanceRequest
import works.windmill.core.hearAllowance
import works.windmill.system.Credential
import works.windmill.system.Method
import works.windmill.system.Network
import works.windmill.system.ServiceRequest

// Reads what is left of a person's AI. The question holds nothing that they wrote, so it goes also while Coach is off.
class AllowanceReader(private val network: Network, private val passes: AiPasses, private val tell: (AppEvent) -> Unit) {
    // Of an account, or of this phone alone. None where the service does not say.
    suspend fun read(account: String?): HeardAllowance? {
        val asked = allowanceRequest(account)
        val pass = (passes.newPass(asked.usage) as? Passed.Ready)?.pass ?: return null
        val request = ServiceRequest(asked.path, headers = emptyMap(), Credential(pass.token()), body = null, LONGEST_ANSWER, Method.GET)

        val began = TimeSource.Monotonic.markNow()
        val answer = withTimeoutOrNull(LONGEST_WAIT) { network.send(request) }
        val took = began.elapsedNow().inWholeMilliseconds.toUInt()

        val status = answer?.status?.toUShort()
        val heard = hearAllowance(status, answer?.body ?: ByteArray(0))
        heard.failure?.let { tell(AppEvent.ApiRequestFailed(ApiOperation.READ_ALLOWANCE, it, status, took)) }

        return heard.takeIf { it.allowance != null }
    }

    private companion object {
        val LONGEST_WAIT = 10.seconds
        const val LONGEST_ANSWER = 64L * 1024
    }
}
