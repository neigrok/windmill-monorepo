package works.windmill.app.ai

import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.app.PhoneDevice
import works.windmill.core.AiCall
import works.windmill.core.AiFeature
import works.windmill.core.CallNext
import works.windmill.core.CallOver
import works.windmill.core.CallRequest
import works.windmill.core.PassUse
import works.windmill.core.SignedPass
import works.windmill.core.Turn
import works.windmill.system.Credential
import works.windmill.system.ServiceStream
import works.windmill.system.StreamedBody
import works.windmill.system.StreamedRequest
import works.windmill.system.StreamingNetwork

// The line to the AI service. It carries what a call asks for and tells it what came, and decides nothing. Whoever lets go of a call closes its connection: the person, a screen that is left, or a sign-out.
class AiLine(
    private val phone: PhoneDevice,
    private val lane: PhoneDevice.Lane,
    private val network: StreamingNetwork,
    private val passes: AiPasses,
    private val scope: CoroutineScope,
) {
    private val carried = mutableMapOf<AiCall, Job>()

    // The question under a name of its own, or none where it could not be begun.
    suspend fun begin(usage: PassUse, feature: AiFeature, label: String, body: String): AiCall? {
        val begun = lane.ask { it.beginAiCall(usage, feature, label, body) }
        phone.tell(begun.turn)

        return begun.call
    }

    // How the call ended, or none where its person is no longer the one who uses the phone. `onWords` is given the words as they come.
    suspend fun carry(call: AiCall, onWords: (String) -> Unit): CallOver? = coroutineScope {
        val carrying = async { carriedToItsEnd(call, onWords) }
        carried[call] = carrying

        try {
            carrying.await()
        } catch (_: CancellationException) {
            currentCoroutineContext().ensureActive()
            null
        } finally {
            carried -= call
        }
    }

    // The account has come to rest. A call of somebody else is let go.
    fun letGoOfOthers() {
        scope.launch {
            for ((call, carrying) in carried.toMap()) {
                if (!lane.ask { call.isSeated() }) carrying.cancel()
            }
        }
    }

    private suspend fun carriedToItsEnd(call: AiCall, onWords: (String) -> Unit): CallOver {
        var pass: SignedPass? = null

        while (true) {
            val now = lane.ask { call.next() }
            val left = now.leftMillis.toLong().milliseconds
            when (val next = now.next) {
                is CallNext.Over -> return next.over
                is CallNext.Waits -> {
                    delay(left)
                    phone.tell(lane.ask { call.wake() })
                }
                is CallNext.NeedsPass -> {
                    val found = withTimeoutOrNull(left) { passes.pass(next.usage, next.expired) }
                    pass = (found as? Passed.Ready)?.pass
                    phone.tell(lane.ask { call.heard(found) })
                }
                is CallNext.Sends -> {
                    val under = Credential(checkNotNull(pass).token())
                    val isInTime = withTimeoutOrNull(left) { answered(call, next.request, under, onWords) } != null
                    phone.tell(lane.ask { if (isInTime) call.endAnswer() else call.wake() })
                }
            }
        }
    }

    private fun AiCall.heard(found: Passed?): Turn = when (found) {
        is Passed.Ready -> hearPass(found.pass.number(), refusal = null)
        is Passed.Refused -> hearPass(number = null, found.code)
        Passed.Lost -> hearPass(number = null, refusal = null)
        null -> wake()
    }

    // The connection is closed as this returns, and so when the call has heard what it waited for.
    private suspend fun answered(call: AiCall, request: CallRequest, pass: Credential, onWords: (String) -> Unit) {
        val body = if (request.isPut()) StreamedBody(request.contentType(), request.body()) else null
        val sent = StreamedRequest(request.path(), emptyMap(), pass, body, LONGEST_SILENCE)

        network.stream(sent) { answer -> read(call, answer, onWords) }
    }

    private suspend fun read(call: AiCall, answer: ServiceStream, onWords: (String) -> Unit) {
        lane.ask { call.beginAnswer(answer.status.toUShort(), answer.contentType) }

        while (true) {
            val piece = answer.next() ?: return
            val heard = lane.ask { call.hearBytes(piece) }
            phone.tell(heard.turn)
            if (heard.words.isNotEmpty()) onWords(heard.words)
            if (heard.isOver) return
        }
    }

    private companion object {
        // The service says something at least every 15 seconds, so four of them without a word mean that it is gone.
        val LONGEST_SILENCE = 60.seconds
    }
}
