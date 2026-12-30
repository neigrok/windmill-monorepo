package works.windmill.app

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import works.windmill.core.AppEvent
import works.windmill.core.Arrival
import works.windmill.core.ArrivalStep
import works.windmill.core.Device
import works.windmill.core.LaneName
import works.windmill.core.RestoreStage

// What a sign-in brings back, as far as it came by now, or none where nothing is on its way.
fun interface Arrivals {
    suspend fun look(): Arrival?
}

class StoredArrival(private val phone: PhoneDevice) : Arrivals {
    private val lane = phone.Lane()

    override suspend fun look(): Arrival? {
        val looked = lane.ask(Device::lookAtArrival)
        phone.tell(looked.turn)

        return looked.arrival
    }
}

// What a sign-in brings back to a phone that nobody had gone into a room on. The library says when which room opens, and
// this looks again until all of it is here.
@Stable
class ArrivalKeeper(private val arrivals: Arrivals, private val tell: (AppEvent) -> Unit, private val scope: CoroutineScope) {
    private var looking: Job? = null

    // Whether a sign-in may have ended since the look that is on its way was asked for.
    private var isAskedAgain = false

    // Whether a room is open already: the one it leads to, or another that the person went into.
    private var isOpen = false
    private val front = MutableStateFlow(true)
    val isInFront get() = front.value

    // What stands on the page, and none before anything is known or once a room was gone into.
    var arrival by mutableStateOf<Arrival?>(null)
        private set

    // The room to go into, for the pages to follow.
    var opening by mutableStateOf<LaneName?>(null)
        private set

    // Nothing comes of it where no sign-in brings anything back. One whose room is open may still wait for its end, and
    // gives way to the next.
    fun begin() {
        isAskedAgain = true
        if (looking?.isActive == true && !isOpen) return

        looking?.cancel()
        isOpen = false
        looking = scope.launch { bringBack() }
    }

    // The person is in a room, and nothing leads them any more.
    fun follow() {
        isOpen = true
        opening = null
        arrival = null
    }

    // Nobody looks while the app is behind.
    fun hearFront(isInFront: Boolean) {
        front.value = isInFront
    }

    private fun open(room: LaneName) {
        isOpen = true
        opening = room
    }

    private suspend fun bringBack() {
        var last: LaneName? = null
        while (true) {
            front.first { it }
            isAskedAgain = false
            val found = arrivals.look()

            // Nothing was on its way as this look was asked for. By now something may be.
            if (found == null && isAskedAgain) continue
            if (found == null) break

            // Rooms that no service counts are gone into without a word.
            val isCounted = found.rows.isNotEmpty()
            if (last == null && isCounted) told(RestoreStage.STARTED)
            val step = found.step
            last = step.room

            if (step is ArrivalStep.Waits) {
                if (!isOpen) arrival = found
            } else if (!isOpen) {
                open(step.room)
                if (isCounted) told(RestoreStage.ROOM_OPENED)
            }
            if (step is ArrivalStep.Whole) told(RestoreStage.COMPLETE)

            delay(if (isOpen) ONCE_OPEN else BEFORE_IT_OPENS)
        }

        // A store that does not say any more keeps nobody on the page.
        last?.let { if (!isOpen) open(it) }
    }

    private fun told(stage: RestoreStage) = tell(AppEvent.SignInRestore(stage))

    private companion object {
        val BEFORE_IT_OPENS = 500.milliseconds

        // Nobody sees the count any more, and only its end is told.
        val ONCE_OPEN = 5.seconds
    }
}

val ArrivalStep.room: LaneName
    get() = when (this) {
        is ArrivalStep.Waits -> opening
        is ArrivalStep.Opens -> opening
        is ArrivalStep.Whole -> opening
    }
