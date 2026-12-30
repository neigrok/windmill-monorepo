package works.windmill.app.ai

import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import works.windmill.app.PhoneDevice
import works.windmill.core.AiCall
import works.windmill.core.AiFeature
import works.windmill.core.CallNext
import works.windmill.core.CallOver
import works.windmill.core.PassUse
import works.windmill.core.Turn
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
        val way = AiWay(network, passes)
        val reader = CallReader(call, onWords)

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
                    val found = way.findPass(next.usage, next.expired, left)
                    phone.tell(lane.ask { call.heard(found) })
                }
                is CallNext.Sends -> {
                    val isInTime = way.isAnswered(next.request, left, reader)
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

    private inner class CallReader(private val call: AiCall, private val onWords: (String) -> Unit) : AnswerReader {
        override suspend fun begin(status: UShort, contentType: String) = lane.ask { call.beginAnswer(status, contentType) }

        override suspend fun hear(bytes: ByteArray): Boolean {
            val heard = lane.ask { call.hearBytes(bytes) }
            phone.tell(heard.turn)
            if (heard.words.isNotEmpty()) onWords(heard.words)

            return heard.isOver
        }
    }
}
