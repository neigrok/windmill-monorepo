package works.windmill.app

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.core.AppEvent
import works.windmill.core.Arrival
import works.windmill.core.ArrivalStep
import works.windmill.core.Device
import works.windmill.core.LaneName
import works.windmill.core.RestoreStage

// What a sign-in brings back to a phone that nobody had gone into a room on. The library says when which room opens, and
// this looks again until all of it is here.
@Stable
class ArrivalKeeper(private val phone: PhoneDevice, private val tell: (AppEvent) -> Unit, private val scope: CoroutineScope) {
    private val lane = phone.Lane()
    private var looking: Job? = null

    // A sign-in from Where to start? is on its way, and may still ask its person something.
    var isExpected by mutableStateOf(false)
        private set

    // What stands on the page, and none before anything is known or once a room was gone into.
    var arrival by mutableStateOf<Arrival?>(null)
        private set

    // The room to go into, for the pages to follow.
    var opening by mutableStateOf<LaneName?>(null)
        private set

    fun expect() {
        isExpected = true
    }

    // The sign-in has ended. Whoever went elsewhere meanwhile is not led away from there.
    fun begin(leads: Boolean) {
        isExpected = false
        if (!leads || looking?.isActive == true) return

        looking = scope.launch { bringBack() }
    }

    fun follow() {
        opening = null
        arrival = null
    }

    private suspend fun bringBack() {
        var isOpen = false
        fun open(room: LaneName) {
            isOpen = true
            opening = room
        }

        var last: LaneName? = null
        while (true) {
            val looked = lane.ask(Device::lookAtArrival)
            phone.tell(looked.turn)
            val found = looked.arrival ?: break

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

            delay(BETWEEN_LOOKS)
        }

        // A store that does not say any more keeps nobody on the page.
        last?.let { if (!isOpen) open(it) }
    }

    private fun told(stage: RestoreStage) = tell(AppEvent.SignInRestore(stage))

    private companion object {
        val BETWEEN_LOOKS = 500.milliseconds
    }
}

val ArrivalStep.room: LaneName
    get() = when (this) {
        is ArrivalStep.Waits -> opening
        is ArrivalStep.Opens -> opening
        is ArrivalStep.Whole -> opening
    }
