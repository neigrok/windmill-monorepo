package works.windmill.app.ai

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.app.PhoneDevice
import works.windmill.core.CoachTurn
import works.windmill.core.Device
import works.windmill.core.LaneName
import works.windmill.core.SignedIn
import works.windmill.core.Turn
import works.windmill.core.TurnNext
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

// The turn under way, as a screen shows it.
class RunningTurn(val lane: LaneName) {
    // The person pressed Stop. It is over for them now, though its last answer is still read to the end.
    var isStopping by mutableStateOf(false)
        internal set
}

// Carries the one turn of a Coach that this phone has under way: it does what the library says is next and tells it what came of that. The turn goes on with nobody looking, and whoever waits for it and goes stops nothing. Its scope runs on one thread.
class CoachTurns(
    private val phone: PhoneDevice,
    private val phoneFile: PhoneDevice.Lane,
    private val network: StreamingNetwork,
    private val passes: AiPasses,
    private val coaches: () -> List<ProductCoach>,
    private val staying: Staying,
    private val scope: CoroutineScope,
) {
    private class Carried(val turn: CoachTurn, val job: Job)

    // One turn at a time: nobody holds the line, somebody has only begun, or a turn waits for the service.
    private enum class Line { Free, Begun, Answers }

    private val line = MutableStateFlow(Line.Free)
    private val stops = Channel<Unit>(Channel.CONFLATED)
    private var carried: Carried? = null

    var running by mutableStateOf<RunningTurn?>(null)
        private set

    // Whether the question was sent. It is not while another one is answered, and whatever an earlier process left is ended first. Whoever has only begun, as the app does at each start to see what was left, is through in a moment, and a question waits for that.
    suspend fun ask(begin: (Device, String?) -> CoachTurn?): Boolean = scope.async {
        while (!line.compareAndSet(Line.Free, Line.Begun)) {
            if (line.first { it != Line.Begun } == Line.Answers) return@async false
        }

        var isCarried = false
        try {
            takeUp()
            val turn = begun(begin) ?: return@async false

            scope.launch {
                try {
                    carry(turn)
                } finally {
                    line.value = Line.Free
                }
            }
            isCarried = true
            true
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
        running?.isStopping = true

        scope.launch {
            phone.tell(phone.lane(stopped.lane()).ask { stopped.stop() })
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
        for (coach in coaches()) begun(coach::takeUp)?.let { carry(it) }
    }

    private suspend fun begun(begin: (Device, String?) -> CoachTurn?): CoachTurn? {
        val found = phoneFile.ask { it.signedIn() }
        phone.tell(found.turn)

        val account = when (val signedIn = found.signedIn) {
            is SignedIn.Account -> signedIn.account
            SignedIn.Nobody -> null
            is SignedIn.Paused, null -> return null
        }
        return phoneFile.ask { begin(it, account) }
    }

    private suspend fun carry(turn: CoachTurn) {
        stops.tryReceive()
        running = RunningTurn(turn.lane())
        val carrying = scope.launch { carryToItsEnd(turn) }
        carried = Carried(turn, carrying)

        try {
            carrying.join()
        } finally {
            carried = null
            running = null
        }
    }

    private suspend fun carryToItsEnd(turn: CoachTurn) {
        val lane = phone.lane(turn.lane())
        val way = AiWay(network, passes)
        val reader = TurnReader(turn, lane)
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
                    line.value = Line.Answers
                    staying.begin()
                }
                when (next) {
                    is TurnNext.Over -> return
                    is TurnNext.Steps -> phone.tell(lane.ask { turn.step() })
                    is TurnNext.Waits -> {
                        withTimeoutOrNull(left) { stops.receive() }
                        phone.tell(lane.ask { turn.wake() })
                    }
                    is TurnNext.NeedsPass -> {
                        val found = way.findPass(next.usage, next.expired, left)
                        phone.tell(lane.ask { turn.heard(found) })
                    }
                    is TurnNext.Sends -> {
                        val isInTime = way.isAnswered(next.request, left, reader)
                        phone.tell(lane.ask { if (isInTime) turn.endAnswer() else turn.wake() })
                    }
                }
            }
        } finally {
            if (isStaying) staying.end()
        }
    }

    private fun CoachTurn.heard(found: Passed?): Turn = when (found) {
        is Passed.Ready -> hearPass(found.pass.number(), refusal = null)
        is Passed.Refused -> hearPass(number = null, found.code)
        Passed.Lost -> hearPass(number = null, refusal = null)
        null -> wake()
    }

    private inner class TurnReader(private val turn: CoachTurn, private val lane: PhoneDevice.Lane) : AnswerReader {
        override suspend fun begin(status: UShort, contentType: String) = lane.ask { turn.beginAnswer(status, contentType) }

        override suspend fun hear(bytes: ByteArray): Boolean {
            val heard = lane.ask { turn.hearBytes(bytes) }
            phone.tell(heard.turn)

            return heard.isOver
        }
    }
}
