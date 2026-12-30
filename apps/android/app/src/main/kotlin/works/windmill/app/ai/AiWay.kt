package works.windmill.app.ai

import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.core.CallRequest
import works.windmill.core.PassUse
import works.windmill.core.SignedPass
import works.windmill.system.Credential
import works.windmill.system.ServiceStream
import works.windmill.system.StreamedBody
import works.windmill.system.StreamedRequest
import works.windmill.system.StreamingNetwork

// Hears one answer of the AI service as it comes.
interface AnswerReader {
    suspend fun begin(status: UShort, contentType: String)

    // Whether nothing more of it is listened to.
    suspend fun hear(bytes: ByteArray): Boolean
}

// The way of one question to the AI service: the pass it goes under now, and each request that it makes.
class AiWay(private val network: StreamingNetwork, private val passes: AiPasses) {
    private var pass: SignedPass? = null

    // None where it took longer than it may.
    suspend fun findPass(usage: PassUse, expired: ULong?, longest: Duration): Passed? {
        val found = withTimeoutOrNull(longest) { passes.pass(usage, expired) }
        pass = (found as? Passed.Ready)?.pass

        return found
    }

    // Whether it was over in time, with an answer or without one. The connection is closed as this returns, and so when the reader has heard what it waited for.
    suspend fun isAnswered(request: CallRequest, longest: Duration, reader: AnswerReader): Boolean {
        val body = if (request.isPut()) StreamedBody(request.contentType(), request.body()) else null
        val under = Credential(checkNotNull(pass).token())
        val sent = StreamedRequest(request.path(), emptyMap(), under, body, LONGEST_SILENCE)

        val isInTime = withTimeoutOrNull(longest) {
            network.stream(sent) { answer -> read(answer, reader) }
            true
        }
        return isInTime == true
    }

    private suspend fun read(answer: ServiceStream, reader: AnswerReader) {
        reader.begin(answer.status.toUShort(), answer.contentType)

        while (true) {
            val piece = answer.next() ?: return
            if (reader.hear(piece)) return
        }
    }

    private companion object {
        // The service says something at least every 15 seconds, so four of them without a word mean that it is gone.
        val LONGEST_SILENCE = 60.seconds
    }
}
