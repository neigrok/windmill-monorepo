package works.windmill.app.ai

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.app.PhoneDevice
import works.windmill.app.ServiceCalls
import works.windmill.coach.FieldKey
import works.windmill.core.ApiFailure
import works.windmill.core.CoachTurn
import works.windmill.core.Device
import works.windmill.core.LaneName
import works.windmill.core.SignedIn
import works.windmill.core.Turn
import works.windmill.core.TurnNext
import works.windmill.core.TurnOver
import works.windmill.system.Holding
import works.windmill.system.SessionVault
import works.windmill.system.StreamingNetwork

// A product that has a Coach on this phone.
fun interface ProductCoach {
    // What an earlier process left running of this person's, or of whoever uses the phone without an account. None where somebody has taken it up already.
    fun takeUp(device: Device, account: String?): CoachTurn?
}

// What the phone does for as long as a turn waits for the service, whether anybody looks or not.
interface Staying {
    fun begin()

    fun end()
}

// The turn under way, as a screen shows it. Its field is none where an earlier process had asked.
class RunningTurn(val lane: LaneName, val field: FieldKey? = null) {
    // Where its question stands, once the turn waits for something. None of one that an earlier process left.
    var conversation by mutableStateOf<String?>(null)
        internal set

    // How often the words of its answer were written, or may have been. Only its conversation is read again for them.
    var textWrites by mutableIntStateOf(0)
        internal set

    // Whether its answer broke off on the way and is asked for again.
    var isReconnecting by mutableStateOf(false)
        internal set

    // Whether it stands there now, or never will.
    internal val placed = CompletableDeferred<Unit>()

    internal val ended = CompletableDeferred<TurnOver>()

    // None where the question is in its field again, or never left it.
    suspend fun findConversation(): String? {
        placed.await()

        return conversation
    }

    suspend fun findEnd(): TurnOver = ended.await()

    // The person pressed Stop. It is over for them now, though its last answer is still read to the end.
    var isStopping by mutableStateOf(false)
        internal set
}

// What came of a question that asked for the line.
sealed interface AskedTurn {
    data class Runs(val turn: RunningTurn) : AskedTurn

    // It was not sent, for another turn waits for the service.
    data class HeldUp(val by: RunningTurn) : AskedTurn

    data object NotSent : AskedTurn
}

// Carries the one turn of a Coach that this phone has under way: it does what the library says is next and tells it what came of that. The turn goes on with nobody looking, and whoever waits for it and goes stops nothing. Its scope runs on one thread.
class CoachTurns(
    private val phone: PhoneDevice,
    private val phoneFile: PhoneDevice.Lane,
    private val network: StreamingNetwork,
    private val passes: AiPasses,
    private val calls: ServiceCalls,
    private val vault: SessionVault,
    private val coaches: () -> List<ProductCoach>,
    private val staying: Staying,
    private val onChanged: (LaneName) -> Unit,
    private val onOver: suspend (CoachTurn, RunningTurn, TurnOver) -> Unit,
    private val scope: CoroutineScope,
) {
    private class Carried(val turn: CoachTurn, val job: Job)

    // One turn at a time: nobody holds the line, somebody has only begun, or a turn waits for the service.
    private sealed interface Line {
        data object Free : Line

        data object Begun : Line

        data class Answers(val turn: RunningTurn) : Line
    }

    private val line = MutableStateFlow<Line>(Line.Free)
    private val stops = Channel<Unit>(Channel.CONFLATED)
    private var carried: Carried? = null

    var running by mutableStateOf<RunningTurn?>(null)
        private set

    // The turn of a question. It is not sent while another one is answered, and whatever an earlier process left is ended first. Whoever has only begun, as the app does at each start to see what was left, is through in a moment, and a question waits for that.
    suspend fun ask(field: FieldKey, begin: (Device, String?) -> CoachTurn?): AskedTurn = scope.async {
        while (!line.compareAndSet(Line.Free, Line.Begun)) {
            val held = line.first { it != Line.Begun }
            if (held is Line.Answers) return@async AskedTurn.HeldUp(held.turn)
        }

        var isCarried = false
        try {
            takeUp()
            val turn = begun(begin) ?: return@async AskedTurn.NotSent

            val shown = RunningTurn(turn.lane(), field)
            scope.launch {
                try {
                    carry(turn, shown)
                } finally {
                    line.value = Line.Free
                }
            }
            isCarried = true
            AskedTurn.Runs(shown)
        } finally {
            if (!isCarried) line.value = Line.Free
        }
    }.await()

    // Ends whatever an earlier process left running, and returns once no turn runs.
    suspend fun finish() = scope.async {
        while (!line.compareAndSet(Line.Free, Line.Begun)) line.first { it == Line.Free }

        try {
            takeUp()
        } finally {
            line.value = Line.Free
        }
    }.await()

    // What the service may have taken already is read to its end, so nothing is cut off here.
    fun stop() {
        val stopped = carried?.turn ?: return
        val shown = running ?: return
        shown.isStopping = true

        scope.launch {
            tell(shown.lane, phone.lane(shown.lane).ask { stopped.stop() })
            stops.trySend(Unit)
        }
    }

    // The account has come to rest. The library has ended the turn of whoever left, and here its connection is closed.
    fun letGoOfOthers() {
        val held = carried ?: return

        scope.launch {
            if (phoneFile.ask { held.turn.isOver() }) held.job.cancel()
        }
    }

    // The library gives each turn that was left to one who comes for it, and nothing to the next.
    private suspend fun takeUp() {
        for (coach in coaches()) begun(coach::takeUp)?.let { carry(it, RunningTurn(it.lane())) }
    }

    private suspend fun begun(begin: (Device, String?) -> CoachTurn?): CoachTurn? {
        val found = phoneFile.ask { it.signedIn() }
        phone.tell(found.turn)

        // The library begins nothing of nobody's while the phone holds an account, as where that is paused.
        val account = when (val signedIn = found.signedIn) {
            is SignedIn.Account -> signedIn.account
            SignedIn.Nobody, is SignedIn.Paused, null -> null
        }
        return phoneFile.ask { begin(it, account) }
    }

    private suspend fun carry(turn: CoachTurn, shown: RunningTurn) {
        running = shown
        val carrying = scope.launch { carryToItsEnd(turn, shown) }
        carried = Carried(turn, carrying)

        try {
            carrying.join()
        } finally {
            carried = null
            running = null
            line.value = Line.Begun
            shown.placed.complete(Unit)
            shown.ended.complete(TurnOver.Gone)
        }
    }

    private class Done(val turn: Turn, val textWrites: Int, val isReconnecting: Boolean, val showsInMillis: ULong?)

    // Whatever a call has written is shown again: of an answer that grows its words, and else the whole product.
    private fun tell(lane: LaneName, turn: Turn) {
        phone.tell(turn)

        if (lane in turn.changed) onChanged(lane)
    }

    private suspend fun carryToItsEnd(turn: CoachTurn, shown: RunningTurn) = coroutineScope {
        val lane = phone.lane(shown.lane)
        // Waits for the moment to show the words that came last, for it may be long before the service says anything more.
        var showing: Job? = null
        suspend fun act(call: () -> Turn) {
            val done = lane.ask { Done(call(), turn.textWrites().toInt(), turn.isReconnecting(), turn.showsInMillis()) }
            tell(shown.lane, done.turn)
            shown.textWrites = done.textWrites
            shown.isReconnecting = done.isReconnecting

            val left = done.showsInMillis ?: return
            if (showing != null) return
            showing = launch {
                delay(left.toLong())
                showing = null
                act { turn.showText() }
            }
        }
        val way = AiWay(network, passes)
        val reader = TurnReader(turn, lane, ::act)
        var isStaying = false

        try {
            while (true) {
                val now = lane.ask { turn.next() }
                val left = now.leftMillis.toLong().milliseconds
                val next = now.next

                // Where an earlier process left nothing the turn is over by its first step, and nobody has to stay for that.
                val waitsForService = next !is TurnNext.Steps && next !is TurnNext.Over
                if (waitsForService && !isStaying) {
                    isStaying = true
                    line.value = Line.Answers(shown)
                    staying.begin()

                    // Not before it waits: a question that cannot go is back in its field by then.
                    shown.conversation = lane.ask { turn.conversation() }
                    shown.placed.complete(Unit)
                }
                when (next) {
                    is TurnNext.Over -> {
                        if (next.over != TurnOver.Gone) onOver(turn, shown, next.over)
                        shown.ended.complete(next.over)
                        return@coroutineScope
                    }
                    is TurnNext.Steps -> act { turn.step() }
                    is TurnNext.Waits -> {
                        withTimeoutOrNull(left) { stops.receive() }
                        act { turn.wake() }
                    }
                    is TurnNext.NeedsPass -> {
                        val found = way.findPass(next.usage, next.expired, left)
                        act { turn.heard(found) }
                    }
                    is TurnNext.Sends -> {
                        val isInTime = way.isAnswered(next.request, left, reader)
                        act { if (isInTime) turn.endAnswer() else turn.wake() }
                    }
                    is TurnNext.Asks -> next.call.use { call ->
                        // Without the account's session there is nobody to ask for, and the turn hears of no answer.
                        val session = (next.account?.let { vault.holding(it) } as? Holding.Kept)?.credential
                        if (session == null) {
                            act { turn.hearLink(status = null, ByteArray(0)).turn }
                            return@use
                        }

                        calls.carry(call, session) { status, body ->
                            var failure: ApiFailure? = null
                            act {
                                val heard = turn.hearLink(status, body)
                                failure = heard.failure
                                heard.turn
                            }

                            Unit to failure
                        }
                    }
                }
            }
        } finally {
            showing?.cancel()
            if (isStaying) staying.end()
        }
    }

    private fun CoachTurn.heard(found: Passed?): Turn = when (found) {
        is Passed.Ready -> hearPass(found.pass.number(), refusal = null)
        is Passed.Refused -> hearPass(number = null, found.code)
        Passed.Lost -> hearPass(number = null, refusal = null)
        null -> wake()
    }

    private class TurnReader(
        private val turn: CoachTurn,
        private val lane: PhoneDevice.Lane,
        private val act: suspend (() -> Turn) -> Unit,
    ) : AnswerReader {
        override suspend fun begin(status: UShort, contentType: String) = lane.ask { turn.beginAnswer(status, contentType) }

        override suspend fun hear(bytes: ByteArray): Boolean {
            var isOver = false
            act {
                val heard = turn.hearBytes(bytes)
                isOver = heard.isOver
                heard.turn
            }

            return isOver
        }
    }
}
