package works.windmill.app.talk

import java.util.TimeZone
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import works.windmill.app.PhoneDevice
import works.windmill.app.ai.Staying
import works.windmill.core.LaneName
import works.windmill.core.MicrophoneStop
import works.windmill.core.TalkFeel
import works.windmill.core.TalkHeard
import works.windmill.core.TalkOrder
import works.windmill.core.TalkRequest
import works.windmill.core.TalkShown
import works.windmill.core.TalkTurn
import works.windmill.system.LiveSocket
import works.windmill.system.Microphone
import works.windmill.system.MicrophoneEnd

// Carries out what Talk says is to be done, and tells it what came of that. It decides nothing. Words may still come where nobody looks any more, so it lives as long as the process does. Its scope runs on one thread.
class TalkKeeper(
    private val phone: PhoneDevice,
    private val microphone: Microphone,
    private val line: TalkLine,
    private val staying: Staying,
    // The room has read what was written by the time it returns, so the page never stands without words that were on it.
    private val onWritten: suspend () -> Unit,
    private val onEvents: () -> Unit,
    private val scope: CoroutineScope,
) {
    private val lane = phone.Lane()

    // What happened, in its order. A sound comes after all of it, and the microphone waits until it is taken.
    private val happened = Channel<TalkHeard>(Channel.UNLIMITED)
    private val sounds = Channel<ByteArray>()

    // The requests and the door that are under way, by their numbers.
    private val carried = mutableMapOf<ULong, Job>()
    private val sayings = mutableMapOf<ULong, Channel<(LiveSocket) -> Unit>>()
    // Held for as long as the microphone is open, so no two takes have it open at once, however they follow each other.
    private val opening = Mutex()
    private var listening: Job? = null
    private var waking: Job? = null

    private val felt = MutableSharedFlow<TalkFeel>(extraBufferCapacity = 8)
    private val told = MutableStateFlow(TalkShown(phase = null, isChecking = false, listening = null, page = null, answer = null))
    private val isUnderWay = MutableStateFlow(false)
    private val asksMicrophone = MutableStateFlow(false)

    val shown: StateFlow<TalkShown> = told

    // For the hand that is there as it happens.
    val feels: Flow<TalkFeel> = felt

    // The person is to be asked for the microphone, by whoever takes the question.
    val question: StateFlow<Boolean> = asksMicrophone

    init {
        scope.launch {
            while (true) {
                val heard = select {
                    happened.onReceive { it }
                    sounds.onReceive { TalkHeard.Frame(it) }
                }
                follow(lane.ask { it.hearTalk(heard, TimeZone.getDefault().id) })
            }
        }
    }

    fun hear(heard: TalkHeard) {
        happened.trySend(heard)
    }

    // Whatever was typed is saved by now.
    fun press() = hear(TalkHeard.Pressed(microphone.isAllowed))

    // Whether it is still to be asked, which one alone hears.
    fun takeQuestion(): Boolean = asksMicrophone.compareAndSet(expect = true, update = false)

    // Returns once no words are to come any more.
    suspend fun finish() {
        isUnderWay.first { !it }
    }

    private suspend fun follow(turn: TalkTurn) {
        phone.tell(turn.turn)
        if (LaneName.JOURNAL in turn.turn.changed) onWritten()

        for (order in turn.orders) carryOut(order)
        waking?.cancel()
        waking = turn.wakesAfterMs?.let { scope.launch { wakeAfter(it) } }

        turn.feel?.let(felt::tryEmit)
        told.value = turn.shown
        if (!turn.shown.isChecking) asksMicrophone.value = false
        stay(turn.isUnderWay)
        if (turn.hasEvents) onEvents()
    }

    private fun carryOut(order: TalkOrder) {
        when (order) {
            TalkOrder.AskMicrophone -> asksMicrophone.value = true
            TalkOrder.OpenMicrophone -> listen()
            TalkOrder.CloseMicrophone -> listening?.cancel()
            is TalkOrder.ReadPlan -> carry(order.number) { line.readPlan(order.number, order.account) }
            is TalkOrder.Read -> carry(order.request.number) { line.read(order.request) }
            is TalkOrder.OpenDoor -> openDoor(order.request)
            is TalkOrder.SendSound -> sayings[order.number]?.trySend { it.send(order.sound) }
            is TalkOrder.SendWord -> sayings[order.number]?.trySend { it.send(order.word) }
            is TalkOrder.LetGo -> {
                carried.remove(order.number)?.cancel()
                sayings -= order.number
            }
            TalkOrder.LetGoOfAll -> {
                listening?.cancel()
                carried.values.forEach(Job::cancel)
                carried.clear()
                sayings.clear()
            }
        }
    }

    private fun carry(number: ULong, ask: suspend () -> TalkHeard) {
        carried[number] = scope.launch {
            val heard = ask()
            carried -= number
            sayings -= number
            hear(heard)
        }
    }

    private fun openDoor(request: TalkRequest) {
        val said = Channel<(LiveSocket) -> Unit>(Channel.UNLIMITED)
        sayings[request.number] = said

        carry(request.number) { line.speak(request, said, ::hear) }
    }

    private fun listen() {
        listening = scope.launch {
            val end = opening.withLock { microphone.listen(sounds::send) }

            val stop = when (end) {
                MicrophoneEnd.Taken -> MicrophoneStop.TAKEN
                MicrophoneEnd.Gone -> MicrophoneStop.GONE
                MicrophoneEnd.Failed -> MicrophoneStop.FAILED
            }
            hear(TalkHeard.MicrophoneStopped(stop))
        }
    }

    private suspend fun wakeAfter(millis: ULong) {
        delay(millis.toLong().milliseconds)

        hear(TalkHeard.Woke)
    }

    private fun stay(isNeeded: Boolean) {
        if (isUnderWay.value == isNeeded) return

        isUnderWay.value = isNeeded
        if (isNeeded) staying.begin() else staying.end()
    }
}
